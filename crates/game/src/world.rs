//! The world: all simulation state, advanced one tick at a time, and its checksum.
//!
//! The state is the clock, the random numbers, the players, the map and the units; each
//! subsystem the port adds joins it. [`fields`] classes every field by whether it decides later
//! play; the checksum folds in most of those, and the digest (`crate::digest`) all. The rules (object classes and
//! combat tables) are read-only and shared; storage for units and path searches comes from
//! the caller, so the world never allocates.

pub(crate) mod fields;

use crate::classes::Class;
use crate::combat::Tables;
use crate::command::{Action, Command, Queue, Rejected};
use crate::computer::{aid, groups, intelligence};
use crate::group_unload::UNLOAD;
use crate::map::Map;
use crate::path;
use crate::random::Random;
use crate::time::TICK_MAX;
use crate::units::{UNIT_COUNT_MAX, Unit};

/// Player slots, counting the world itself (animals and neutral objects) as slot 0; scenario
/// files hold 17.
pub use rts_engine::PLAYER_COUNT_MAX;
/// How far the wind turns in a game millisecond at most (`DAT_0082cbc8`).
const WIND_TURN: f32 = 0.005;
/// The bytes `checksum` covers: the tick, the random state, and per player two flags and the
/// stockpile.
const PLAYER_BYTES: usize =
    2 + 4 * STOCKPILE_SLOTS + 8 * RESEARCHED_WORDS + 4 + 1 + crate::techs::EPOCH_COUNT as usize;
const STATE_BYTES: usize = 4 + 4 + PLAYER_BYTES * PLAYER_COUNT_MAX;

/// The largest integer the synchronized generator's integer draws reach exactly: the draw is
/// an `f32` scaled by the span, so spans stay within `f32`'s 24-bit significand.
pub(crate) const RANDOM_INTEGER_MAX: u32 = (1 << 24) - 1;

/// The Citizen tech, whose producers (the town centres) the player counts at `+0xb18`, and the
/// two building techs that count opens and closes (`notes/players.md` 9.6).
pub const CITIZEN_TECH: i32 = 1074;
pub const CAPITOL_TECH: i32 = 1053;
pub const SETTLEMENT_TECH: i32 = 1028;

/// Stockpile slots, indexed by resource type: 2 food, 3 wood, 4 stone, 5 gold, 6 iron (slots 0
/// and 1 are unused, as in the original's `EEPlayer + 0xaf0` and the scenario files).
pub const STOCKPILE_SLOTS: usize = 7;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Player {
    pub present: bool,
    pub resigned: bool,
    /// Out of the game: conquered, or resigned (`EEPlayer + 0x467`).
    pub defeated: bool,
    /// Left standing when the game ended: its result is victory (`EEPlayer+0xa30` is 1).
    pub won: bool,
    /// Its result is defeat (`+0xa30` is 2): conquered, or on the losing side at the end. A
    /// player who left before the end has no result until the end gives it one.
    pub lost: bool,
    pub stockpile: [i32; STOCKPILE_SLOTS],
    /// A bit per tech, by position in the rules' techs.
    pub researched: [u64; RESEARCHED_WORDS],
    /// A bit per player this player is at war with; its own units and allies' are spared by
    /// automatic targeting and friendly-fire rules.
    pub enemies: u32,
    /// The tech tree's current epoch, 0 (Prehistoric) to 13 (Nano), as the tree stores it
    /// (`+0x4e4`: 8 at Waterloo, 10 in the Second World War); triggers test it. Advancing
    /// it by research waits for the epoch techs to be read.
    pub epoch: u8,
    /// Per epoch, the counting techs completed toward opening it (`epoch+0x48`).
    pub epoch_progress: [u8; crate::techs::EPOCH_COUNT as usize],
    /// The running counts the end-game summary and triggers read (`EEPlayer+0x4a8`).
    pub statistics: crate::statistics::Statistics,
    /// Shared line of sight (`EEPlayer+0xb3f`, saved as `EEPlayer-SharedLOSFlag`; on from
    /// `EEPlayer::InitializeState_00557182`, a scenario's player panel sets it): what this
    /// player sees, allies that also share see too (`crate::sharing`).
    pub shared_sight: bool,
    /// The tribute records (`EEPlayer+0xab8`): sent, then received, of each resource
    /// (`crate::player_records`).
    pub tributes:
        [[i32; crate::player_records::TRIBUTE_COLUMNS]; crate::player_records::TRIBUTE_ROWS],
    /// In the shift mode (`EEPlayer+0xb49`, cleared by `EEPlayer::InitializeState_00557182`,
    /// then set and cleared by `Action::ShiftMode`): the person holds Shift, and the airport's
    /// standing commands launch none of its airplanes (`crate::behavior::launches`).
    pub shift_mode: bool,
    /// The instant-build cheat (`EEPlayer+0xb41`, cleared by `EEPlayer::InitializeState_00557182`,
    /// toggled by cheat code 13, `CheatToggleInstantBuild_00520f75`; `crate::cheats`): an
    /// upgrade level takes a millisecond.
    pub instant_build: bool,
    /// When the player went out, by the game's clock (`EEPlayer+0x7a8`, stamped by
    /// `EEWorld::MarkPlayerOut_0052e2b7`); 0 while it has not. The summary's record takes it as
    /// the player's time (`+0x32c`), or the game's end when 0.
    pub out_milliseconds: u32,
    /// The interface graphic (the player's tech tree `+0x4f4`): the last tech effect of kind 12
    /// to 14 sets it to the effect's graphic (`TechEffectSetTreeGraphic_005ba383`), -1 until one
    /// does; the in-game form takes its textures from it (`FUN_0064df36`).
    pub interface_graphic: i32,
}

impl Player {
    /// A slot with nobody in it: nothing stocked, researched or progressed.
    const ABSENT: Player = Player {
        present: false,
        resigned: false,
        defeated: false,
        won: false,
        lost: false,
        stockpile: [0; STOCKPILE_SLOTS],
        researched: [0; RESEARCHED_WORDS],
        enemies: 0,
        epoch: 0,
        epoch_progress: [0; crate::techs::EPOCH_COUNT as usize],
        statistics: crate::statistics::Statistics::EMPTY,
        shared_sight: true,
        tributes: [[0; crate::player_records::TRIBUTE_COLUMNS];
            crate::player_records::TRIBUTE_ROWS],
        shift_mode: false,
        instant_build: false,
        out_milliseconds: 0,
        interface_graphic: -1,
    };

    /// Whether the player only watches, out since the game was made
    /// ([`World::seat_lobby`]): one that goes out in play has resigned or lost.
    pub(crate) fn spectates(&self) -> bool {
        let watches = self.defeated && !self.resigned && !self.lost;
        assert!(!watches || !self.won, "a spectator wins nothing");
        watches
    }

    /// Resigned, defeated and won (`crate::victory`), and shared sight
    /// ([`SHARED_SIGHT`]), one bit each.
    pub fn flags(&self) -> u8 {
        let flags = (u8::from(self.resigned) * crate::victory::RESIGNED)
            | (u8::from(self.defeated) * crate::victory::DEFEATED)
            | (u8::from(self.won) * crate::victory::WON)
            | (u8::from(self.shared_sight) * SHARED_SIGHT)
            | (u8::from(self.lost) * crate::victory::LOST)
            | (u8::from(self.shift_mode) * SHIFT_MODE)
            | (u8::from(self.instant_build) * INSTANT_BUILD);
        assert!(flags < FLAGS_END);
        assert!(!self.won || !self.defeated, "a winner is not beaten");
        assert!(!self.won || !self.lost, "one result");
        flags
    }

    /// The players of a new game of `player_count`: every slot starts absent, with nothing
    /// stocked, researched or progressed; those in the game start at war with every other
    /// player except the world (slot 0), which owns animals and scenery. Scenarios set their own
    /// stances, the world's included; a game whose file lists no teams (every lobby and random
    /// map game) makes the world and every player enemies both ways as it forms its teams
    /// before the first commands (`World::form_teams`, `FUN_0052df23`), so the world's peace
    /// here lasts no tick. The original's `EEPlayer::InitializeState` (00557182) starts every
    /// other slot at war, slots past those in use too; no unit is theirs.
    #[allow(clippy::large_stack_arrays, reason = "the world holds its players by value")]
    fn starting(player_count: u8) -> [Player; PLAYER_COUNT_MAX] {
        let mut players = [Player::ABSENT; PLAYER_COUNT_MAX];
        let at_war = ((1u32 << player_count) - 1) & !1;
        for (index, player) in players[..usize::from(player_count)].iter_mut().enumerate() {
            player.present = true;
            player.enemies = if index == 0 { 0 } else { at_war & !(1 << index) };
        }
        assert!(players[0].enemies == 0, "the world is nobody's enemy");
        assert!(players[usize::from(player_count)..].iter().all(|p| !p.present), "absent");
        players
    }

    pub(crate) fn set_flags(&mut self, flags: u8) {
        assert!(flags < FLAGS_END, "loads reject other bits");
        self.resigned = flags & crate::victory::RESIGNED != 0;
        self.defeated = flags & crate::victory::DEFEATED != 0;
        self.won = flags & crate::victory::WON != 0;
        self.shared_sight = flags & SHARED_SIGHT != 0;
        self.lost = flags & crate::victory::LOST != 0;
        self.shift_mode = flags & SHIFT_MODE != 0;
        self.instant_build = flags & INSTANT_BUILD != 0;
        assert_eq!(self.flags(), flags, "the bits round-trip");
    }
}

/// A player's flag bit for shared sight, beside `crate::victory`'s three standings.
pub const SHARED_SIGHT: u8 = 8;
/// A player's flag bit for the shift mode ([`Player::shift_mode`]).
pub const SHIFT_MODE: u8 = 32;
/// A player's flag bit for the instant-build cheat ([`Player::instant_build`]; version 176).
pub const INSTANT_BUILD: u8 = 64;
/// One past the largest flags byte: seven bits.
pub const FLAGS_END: u8 = 128;
const _: () = assert!(SHARED_SIGHT == 2 * crate::victory::WON);
const _: () =
    assert!(crate::victory::LOST == 2 * SHARED_SIGHT && SHIFT_MODE == 2 * crate::victory::LOST);
const _: () = assert!(INSTANT_BUILD == 2 * SHIFT_MODE && FLAGS_END == 2 * INSTANT_BUILD);

/// Each player's scenario variables (`EEPlayer+0xa44`, ten words; trigger ids 11 to 20).
pub const VARIABLE_COUNT: usize = 10;
/// Words of a player's researched bits: one bit per possible tech.
pub const RESEARCHED_WORDS: usize = crate::techs::TECH_COUNT_MAX / 64;

/// The AI toggles as the game starts: every one on but ignore (bit 6).
pub const AI_TOGGLES_AT_FIRST: u8 = 0b1011_1111;
/// The toggles' bits: active, attack, defend, explore.
pub const AI_ACTIVE: u8 = 1 << 0;
/// The Cheat toggle (`+0xefb`): a computer player's costs scaled by its cost reduction.
pub const AI_CHEAT: u8 = 1 << 1;
pub const AI_ATTACK: u8 = 1 << 2;
pub const AI_DEFEND: u8 = 1 << 3;
pub const AI_EXPLORE: u8 = 1 << 5;
pub const AI_BUILD: u8 = 1 << 4;
pub const AI_GATHER: u8 = 1 << 7;
pub const AI_IGNORE: u8 = 1 << 6;

/// What the game is played by: object classes from `dbobjects`, and the combat tables.
#[derive(Clone, Copy, Debug)]
pub struct Rules<'a> {
    pub classes: &'a [Class],
    pub combat: &'a Tables,
    /// Every tech in use, sorted by id (`techs::load`).
    pub techs: &'a [crate::techs::Tech],
    /// Events, effects and unit sets.
    pub catalog: crate::effects::Catalog<'a>,
}

/// The sight of a new game's players (`RTSPlayer+0x466`, a bit per slot that is off): the
/// constructor (0055f7f6) sets the byte when the player's number is not 0, so only the world's own
/// is off, its units laying no sight down.
const WORLD_SIGHT_OFF: u32 = 1;

#[derive(Debug)]
pub struct World<'a> {
    tick: u32,
    /// The physics step (`EEPhysics+0x88..+0xa4`): how much game time a tick covers, from the
    /// rate and the game speed (`crate::speed`).
    pub(crate) step: crate::time::Step,
    /// The game clock (`EEPhysics+0x94`, and `+0xd0` truncated).
    pub(crate) clock: crate::time::Clock,
    /// The area effects' beat accumulator (`EEPhysics+0x9c`, game milliseconds).
    pub(crate) area_beat: f32,
    /// The wind's yaw ([`World::wind_yaw`]): what the wind's draw is for, read by the view alone.
    wind_yaw: f32,
    pub(crate) random: Random,
    pub(crate) players: [Player; PLAYER_COUNT_MAX],
    pending: Queue,
    pub(crate) map: Map<'a>,
    pub(crate) rules: Rules<'a>,
    pub(crate) units: &'a mut [Unit],
    /// The larger table, until the game takes it ([`World::make_room_for_units`]).
    pub(crate) more_units: Option<&'a mut (dyn crate::units::MoreUnits + 'static)>,
    /// Each unit's hot fields, in step with `units` (`crate::lookup::Hot`).
    pub(crate) hot: &'a mut [crate::lookup::Hot],
    /// Each grid chain's first slot (`crate::lookup`).
    pub(crate) cell_heads: &'a mut [u32],
    /// Every class as each player has it, players × classes, starting as the rules' classes;
    /// techs change these (`notes/economy.md` 2.1, 5.4).
    pub(crate) stats: &'a mut [Class],
    pub(crate) unit_count: u32,
    /// The next unit serial for each player.
    pub(crate) serials: [u32; PLAYER_COUNT_MAX],
    /// Each player's units that keep it in the game, as the original counts them as they come
    /// and go (`+0xb14`, `crate::keep_alive`).
    pub(crate) keep_alive: [i32; PLAYER_COUNT_MAX],
    /// What each player's population as the original holds it (`+0xb10`) has more than its
    /// living units take, or less ([`World::recount_population`]).
    pub(crate) population_apart: [i32; PLAYER_COUNT_MAX],
    pub(crate) path: path::Storage<'a>,
    /// Path searches so far, which stamp the path storage.
    pub(crate) searches: u32,
    /// The path manager: waiting searches and recent requests (`crate::paths`).
    pub(crate) paths: &'a mut crate::paths::Manager,
    /// The computer players' lists of units the path manager gave up on
    /// (`crate::computer::swept`).
    pub(crate) swept: &'a mut crate::computer::swept::Listed,
    /// The slices' memo of the tiles' step terms (`crate::move_costs::Memo`): scratch.
    pub(crate) memo: &'a crate::move_costs::Memo,
    /// The units each tile anchors (`crate::anchors`), derived.
    pub(crate) anchors: &'a mut crate::anchors::Anchors,
    /// The slots of each owner's units, the kept and the queued (`crate::rosters`), derived.
    pub(crate) rosters: &'a mut crate::rosters::Rosters,
    /// What one gatherer's searches found of the trees beside it: scratch.
    pub(crate) passes: &'a crate::behavior::passes::Passes,
    /// The sub-sector graph (`crate::subsectors`), derived, built before it is first needed.
    pub(crate) graph: crate::subsectors::Graph<'a>,
    /// The graph queue (`crate::routes`) and the node pool its searches use.
    pub(crate) routes: &'a mut crate::routes::Queue,
    pub(crate) route_nodes: &'a mut [crate::routes::Node],
    /// A land attack sub-group's route query done at once, for the sub-group that asked
    /// (`crate::computer::land_route`).
    pub(crate) land_found: crate::computer::land_route::Found,
    /// The tick's draw rounded, 0 or 1 (`EEPhysics+0xb0`), which the target scan scrambles its
    /// cells by. Every tick draws it before anything reads it, so it is never saved.
    pub(crate) tick_draw: u8,
    /// The physics ticks the file loaded still owes (`World::run_owed_ticks`), spent at the
    /// start of a game, and the rate they run at, the file's.
    pub(crate) owed_ticks: (u32, u32),
    /// The unit AI scripts and stances, once given ([`World::set_behaviors`]).
    pub(crate) behaviors: Option<crate::behavior::Behaviors<'a>>,
    /// Every graphic's turrets, once given ([`World::set_turrets`]); none before.
    pub(crate) turrets: Option<&'a crate::turrets::Table>,
    /// Every graphic's models, once given ([`World::set_models`]); none before.
    pub(crate) models: Option<crate::models::Table<'a>>,
    /// The retaliation range, squared, of every player no Set AI Variable 48 changed
    /// (`DAT_008d0530`, and each computer player's `+0xc40` from it): `dbcpbehavior` attribute
    /// 48's float squared as the table loads (`FUN_004d070e`); 64 until the edge gives it
    /// ([`World::set_retaliation_range`]).
    pub(crate) retaliation_range_squared: f32,
    /// A bit per player's class holding a media reference (`crate::media_references`).
    pub(crate) media_references: [u64; crate::media_references::REFERENCE_WORDS],
    /// Projectiles in flight, in launch order (`crate::shots`).
    pub(crate) shots: &'a mut [crate::shots::Shot; crate::shots::SHOTS_MAX],
    pub(crate) shot_count: usize,
    /// Ground shots' remains after their impact, oldest first (`crate::remains`).
    pub(crate) remains: &'a mut [crate::remains::Remains; crate::remains::REMAINS_MAX],
    pub(crate) remains_count: usize,
    /// The projectiles this tick's walk ended, on their tiles until its deletions.
    pub(crate) leaving: crate::remains::Leaving,
    /// The ground of the Farms a levelling has reached (`crate::farm_ground`).
    pub(crate) farm_grounds: &'a mut crate::farm_ground::FarmGrounds,
    /// The airplanes queued at the airports (`crate::air_queues`).
    pub(crate) air_queues: crate::air_queues::AirQueues,
    /// How far a file's air traffic totals were from its airports' and airplanes'
    /// (`crate::traffic_load`).
    pub(crate) air_loaded: crate::traffic_load::AirLoaded,
    /// Calamities in progress, in casting order (`crate::calamity`).
    pub(crate) calamities: &'a mut [crate::calamity::Calamity; crate::calamity::CALAMITIES_MAX],
    pub(crate) calamity_count: usize,
    /// The serial the next calamity takes (`Calamity::serial`).
    pub(crate) calamity_serial: u32,
    /// The units replaced this tick, with their replacements, for the tick's end
    /// (`crate::unit_swaps`); empty between ticks, so never saved or hashed.
    pub(crate) unit_swaps: &'a mut crate::unit_swaps::UnitSwaps,
    /// The old bodies of rebuilt units that somebody still names (`crate::gone_bodies`).
    pub(crate) gone_bodies: &'a mut crate::gone_bodies::GoneBodies,
    /// The swaps applied lately, for the lists kept outside the world (`crate::swap_log`); not
    /// saved or hashed.
    pub(crate) swap_log: crate::swap_log::SwapLog,
    /// The environment manager: the weather and the clouds' drift (`crate::environment`).
    pub(crate) environment: crate::environment::Environment,
    /// The animal records herds read (`dbanimals`, [`World::set_animals`]), and every player's
    /// herds (`crate::herds`).
    pub(crate) animals: crate::herds::Animals<'a>,
    pub(crate) herds: crate::herds::Herds<'a>,
    /// The players' patrol groups (`crate::patrol`), indexed by patrol goals.
    /// The towns' patrol points the start made ride with them (`crate::start`).
    pub(crate) patrols: crate::patrol::Patrols,
    /// Every player's towns (`crate::town_list`).
    pub(crate) town_lists: &'a mut crate::town_list::TownLists,
    /// Whether running out of units defeats a player (`crate::victory`).
    pub(crate) conquest: bool,
    /// Wonders a player must hold for half an hour to win (the game's `+0xb88`); 0 for none.
    pub(crate) wonders_needed: u8,
    /// The game's population limit for all players together (the header's word 7, options
    /// `+0x3f0`); 0 for none (`notes/players.md` 6).
    pub(crate) population_limit: u32,
    /// The game options' starting and ending epochs (`+0x3e0`, `+0x3e4` of the world's copy,
    /// `DAT_009187f0` and `DAT_009187f4`), when the game's set-up gave them.
    pub(crate) game_epochs: Option<(u8, u8)>,
    /// Whether a file's load leaves its computer players' units on cliffs alive
    /// ([`World::keep_cliff_strandings`]); false in play.
    pub(crate) cliff_strandings_off: bool,
    /// The draws each computer player's repair owes as a file loads
    /// ([`World::count_repair_draws`]); 0 for every player in play.
    pub(crate) repair_draws: [u32; PLAYER_COUNT_MAX],
    /// Leaves a game saved in play as its file has it, without the set-up's orders
    /// ([`World::keep_as_saved`]); false in play.
    pub(crate) as_saved: bool,
    /// Each player's population bonus over its share (`EEPlayer+0xb1c`): the civilization's
    /// slot 21, the team bonus and the triggers' population (`notes/economy.md` 1.2), which a
    /// change of the game's limit zeroes and lays again.
    pub(crate) population_bonus: [i32; PLAYER_COUNT_MAX],
    /// Each player's techs' population bonus (`EEPlayer+0xb20`, attribute 23), which a change of
    /// the limit keeps.
    pub(crate) population_tech_bonus: [i32; PLAYER_COUNT_MAX],
    /// Each player's disabled techs, a bit per position (a scenario's tech tree, `+0x4c0`;
    /// `notes/economy.md` 4.6), and whether its editor-only techs are open to it.
    /// Once `editor_techs` is set, editor-only techs are closed by their disabled bits alone
    /// (the node's `+0x1e`, set when it is built, `Build` 005bec77; `crate::tech_tree`).
    pub(crate) disabled: [[u64; RESEARCHED_WORDS]; PLAYER_COUNT_MAX],
    pub(crate) editor_techs: [bool; PLAYER_COUNT_MAX],
    /// Each player's techs made obsolete by an event or a stored tree (the node's `+5`,
    /// `SetObsolete` 005bf4c8), apart from those its end epoch passes (`Tech::expired_at`).
    pub(crate) obsolete: [[u64; RESEARCHED_WORDS]; PLAYER_COUNT_MAX],
    /// Each player's techs whose node a trigger reset (`crate::tech_triggers`).
    pub(crate) opened: [[u64; RESEARCHED_WORDS]; PLAYER_COUNT_MAX],
    /// Techs whose node's "may be queued" byte (`+0x1d`) a loaded game left clear with no
    /// queue holding them: the researches that waited as it was saved
    /// (`crate::restore_production`); and those dropped at their turn (`World::drop_unavailable`).
    pub(crate) shut: [[u64; RESEARCHED_WORDS]; PLAYER_COUNT_MAX],
    /// Each computer player's AI toggles as triggers set them (`notes/computer_players.md` 6.2):
    /// bit 0 active, 1 cheat, 2 attack, 3 defend, 4 build, 5 explore, 6 ignore, 7 gather; all on
    /// but ignore at first.
    pub(crate) ai_toggles: [u8; PLAYER_COUNT_MAX],
    /// A computer player's population target (`EEComputerPlayer+0xccc`), which its class
    /// answers for the population cap (slot 31, 004311b9; `notes/computer_players.md` 3.1).
    pub(crate) population_target: [Option<u32>; PLAYER_COUNT_MAX],
    /// What Set AI Variable effects left on each computer player, and the attack re-timings
    /// they posted (`crate::computer::variables`).
    pub(crate) ai_variables: crate::computer::variables::Variables,
    /// The groups scenario effects asked the computer players to make, posted by the trigger
    /// pass for their next step (`crate::computer::scenario_ai`).
    pub(crate) scenario_orders: crate::computer::scenario_ai::Orders,
    /// The computer players' combat managers' task lists (`+0x14`, which Modify AI Military
    /// Target fills, `crate::computer::tasks`).
    pub(crate) tasks: crate::computer::tasks::Tasks<'a>,
    /// The wonders gained they have yet to answer with their wonder flags
    /// (`crate::computer::wonder_response`), and their hit buckets.
    pub(crate) combat: &'a mut crate::computer::tasks::Combat,
    /// What the players' hook is being called for (`crate::participants`), and the tick whose
    /// path sweep they took (`crate::computer::respond`). Never saved: they matter only inside
    /// a step.
    pub(crate) asked: crate::participants::Asked,
    pub(crate) swept_taken: u32,
    /// What the computer players lend the world so a death can be answered inside its `Kill`
    /// (`crate::computer::kill_answer`), whether the world is inside its players' hook, and
    /// whether a computer player is thinking in it, its state held apart from the world, where a
    /// death's answer waits for the hook's end. Never saved: refreshed every step.
    pub(crate) answer_kit: Option<crate::computer::kill_answer::Kit>,
    pub(crate) hooked: bool,
    pub(crate) thinking: bool,
    /// The units the thinking player gained since its think last took them off its units in
    /// training (`computer::demand::settle`): 0 between thinks.
    pub(crate) gained_thinking: u32,
    /// The tick in which the hook left an answer waiting: it is not asked again in it.
    pub(crate) unanswered: u32,
    /// Whether what the next tick's commands read is prepared (`crate::communications`). Never
    /// saved: a load prepares it again.
    pub(crate) commanded: bool,
    /// What each computer player knows of each player (`EECPIntelligencePlayerFile`, by observer
    /// then observed; `notes/computer_players.md` 5.4.1).
    pub(crate) intelligence: [[intelligence::File; PLAYER_COUNT_MAX]; PLAYER_COUNT_MAX],
    /// Each computer player's attack and defence groups (`EECPAttackGroup`,
    /// `notes/computer_players.md` 5.2.1) and its military aid packages (5.4.3).
    pub(crate) groups: &'a mut groups::store::Groups,
    pub(crate) aid: &'a mut [crate::world_tables::Packages; PLAYER_COUNT_MAX],
    /// Each computer player's research candidates, in their shuffled order, and its queued
    /// research (`EECPResearchManager`, `notes/computer_players.md` 3.5.1).
    pub(crate) research: [crate::computer::research::Research; PLAYER_COUNT_MAX],
    /// Each computer player's resource centers and expansion timer, and its wall manager
    /// (`notes/computer_players.md` 4.1.1 and 3.3.1). The centers are the caller's: 0.6 MB, held
    /// here they would be in every frame a world is built in or passed through.
    pub(crate) centers: &'a mut [crate::computer::expansion::Centers],
    /// Scratch, the caller's: the points of the armies being told apart, one of them
    /// (`crate::computer::intelligence`).
    pub(crate) muster: &'a mut [intelligence::Points],
    /// Scratch: the room the state of the computer player that thinks or answers is held in,
    /// out of the world meanwhile (`crate::computer`); what it holds between two is nobody's.
    pub(crate) spare: Option<&'a mut crate::computer::Computer>,
    pub(crate) walls: &'a mut [crate::computer::walls::Walls; PLAYER_COUNT_MAX],
    /// Each computer player's gatherer and food lists (`EECPResourceManager`,
    /// `crate::computer::gatherers`).
    pub(crate) gatherers: &'a mut [crate::computer::gatherers::Gatherers; PLAYER_COUNT_MAX],
    /// The computer players' unit managers' records (`crate::computer::records`): saved, not
    /// hashed.
    pub(crate) records: &'a mut crate::computer::records::Records,
    /// The world's list of complex units (`crate::unit_list`).
    pub(crate) unit_list: &'a mut crate::unit_list::UnitList,
    /// The region table's cells as chains (`crate::region_cells`).
    pub(crate) region_cells: &'a mut crate::region_cells::Cells,
    /// The computer players' own state (`EEComputerPlayer`: its timers, requests, flags and
    /// war state, and the scheduler), kept here so a save carries it; not started until the
    /// computer players first step. With it the hit mailboxes and the cost reductions they lend
    /// the world (`crate::computer::State`).
    pub(crate) computer_state: &'a mut crate::computer::State,
    /// Each computer player's personnel pool (`computer::personnel`), kept apart from its state
    /// because the units' hooks fill it while that state is out thinking.
    pub(crate) personnel: &'a mut [crate::computer::personnel::Pool; PLAYER_COUNT_MAX],
    /// The messages the tick has sent as the local player's input, for the edge to send
    /// (`crate::local_input`); never saved or hashed.
    pub(crate) local_inputs: crate::local_input::LocalInputs,
    /// The player the person at this peer plays (`DAT_00918e84`), set by the edge, for the
    /// cheats that read it (`crate::cheats`); `None` for a world no one plays here. Never saved
    /// or hashed.
    pub(crate) local_player: Option<u8>,
    /// How many times cheat code 23 asked for the phrases in the chat log, for the interface
    /// (`World::take_cheats_listed`); never saved or hashed.
    pub(crate) cheats_listed: u32,
    /// The sounds tech effects of kind 11 played, for the interface (`crate::tech_sound`);
    /// never saved or hashed.
    pub(crate) tech_sounds: crate::tech_sound::Outbox,
    /// A bit per player who sees the whole map (`EEPlayer+0x465`, set and cleared by trigger
    /// player kinds 9 and 10; `notes/triggers.md` 4.2): explored and seen everywhere to the
    /// tests that read the flag (`FUN_00404a8a`, `FUN_0044e46e`).
    pub(crate) sees_all: u32,
    /// A bit per player whose sight is OFF (`RTSPlayer+0x466` clear, read from a file's player
    /// record; a new game's players all see). A player whose sight is off sees everything to
    /// `IsUnitVisibleToPlayer_00631b64`, which answers true before any other test.
    pub(crate) sight_off: u32,
    /// The civilization points triggers gave each player (player kind 6, `FUN_00521b3f`).
    pub(crate) civilization_points: [i32; PLAYER_COUNT_MAX],
    /// Each player's civilization record and in-game purchase (`crate::civilization_purchase`).
    pub(crate) civilizations: crate::civilization_purchase::Civilizations,
    /// The civilization categories the purchase applies powers with.
    pub(crate) civilization_categories: &'a [crate::civilization::Category],
    /// Each player's ten scenario variables (`EEPlayer+0xa44`, resource and attribute ids 11 to
    /// 20): set and changed by trigger resource effects, compared by player attribute
    /// conditions, and read by nothing else (`notes/triggers.md` 3).
    pub(crate) variables: [[i32; VARIABLE_COUNT]; PLAYER_COUNT_MAX],
    /// The trigger manager's chat buffer (`DAT_00918e24 + 0xc0`): the last chat line executed
    /// since the last trigger pass (`crate::chat`).
    pub(crate) chat: crate::chat::Line,
    /// The sun's position, a fraction of a day (`EEWorld+0xb74`), and whether the day cycles
    /// (`EEPhysics+0xe0`): `crate::day`.
    pub(crate) sun: f32,
    /// The game flags and the town counter (`crate::world_options`).
    pub(crate) options: crate::world_options::WorldOptions,
    /// The game was set up from a scenario's file (`DAT_00918819`, `crate::scenario_game`).
    pub(crate) scenario_game: bool,
    pub(crate) day_cycle: bool,
    /// The combat handicap's level (`DAT_00918808`, `notes/combat.md` 1.3): 0 and 2 scale the
    /// family multiplier between human and computer players, 1 leaves it. Both starts of a game
    /// set it ([`World::set_handicap_level`]); a world made otherwise keeps 1, no handicap.
    pub(crate) handicap_level: u8,
    /// The players in use, the world's slot included (`DAT_009183cc`): a scenario's file has
    /// room for 17 slots, of which its header's second word are played; the end of the game
    /// judges only these (`FUN_00531913`). Every slot of a new world is in use until a file says
    /// otherwise (`crate::original::load`).
    pub(crate) players_in_use: u8,
    /// Who had left the game, out with no result, as the world was last loaded, a bit each: the
    /// original shares the population limit out again as a game is loaded, without them
    /// (`World::population_even_share`). Worked out by the load, so no save holds it.
    pub(crate) left_before_load: u32,
    /// The slots a file makes computer players (one bit each: its records of the computer
    /// kind, which `CreateGame_0052599b` builds as `EEComputerPlayer`s with their AI at
    /// `+0x9b4`); every slot but the world's for a world no file made.
    pub(crate) computer_kinds: u32,
    /// The slots a person takes, given before a file loads and taken as it ends
    /// (`crate::seated`); never saved, as it is always empty after the load.
    pub(crate) seated: u32,
    /// The slots whose file's computer player a person took (`crate::seated`), one bit each.
    pub(crate) replaced: u32,
    /// The game variant's gather-time factor (`EEGameVariant+0x34`, dbgamevariant `0xc4`; 1.66
    /// in Standard, 1 in Tournament and scenarios): every gather period but stone's is scaled by
    /// it (`notes/economy.md` 2.3).
    pub(crate) gather_factor: f32,
    /// The game variant's other factors the simulation reads (`crate::variant`).
    pub(crate) variant: crate::variant::Variant,
    /// Each player's starting epoch (`EETechTree+0x4e8`), which the epoch factors compare the
    /// current one against.
    pub(crate) starting_epochs: [u8; PLAYER_COUNT_MAX],
    /// Each player's highest epoch allowed (`EETechTree+0x4ec`, 13 at first): no epoch past it
    /// opens or is researched by play (`crate::epochs`).
    pub(crate) highest_epochs: [u8; PLAYER_COUNT_MAX],
    /// Each player's wonder epoch gap (`EETechTree+0x4f0`, 1 at first): a wonder is available
    /// at the highest epoch or once the current epoch is this far past the starting one.
    pub(crate) wonder_gaps: [u8; PLAYER_COUNT_MAX],
    /// Each player's conversion susceptibility (`player+0xa34`, 1.0 at first; civilization
    /// slot 16) and elevation bonus (`player+0xa3c`, 0 at first; slot 20).
    pub(crate) conversion_susceptibility: [f32; PLAYER_COUNT_MAX],
    /// Each player's powers from its wonders (`game::wonders`).
    pub(crate) wonder_powers: [crate::wonders::Powers; PLAYER_COUNT_MAX],
    /// Each player's attack events (`player+0x928`, `crate::player_events`).
    pub(crate) events: &'a mut [crate::player_events::Events; PLAYER_COUNT_MAX],
    pub(crate) elevation_bonus: [f32; PLAYER_COUNT_MAX],
    /// Each player's war state and attack goal count (`+0xa28`, `+0xab4`; `crate::war`).
    pub(crate) wars: [crate::war::War; PLAYER_COUNT_MAX],
    /// The game is decided (`crate::victory`).
    pub(crate) over: bool,
    /// A player went out since the triggers last ran: `MarkPlayerOut_0052e2b7` ends any
    /// cinematic (`crate::victory`), which the triggers do at their next step.
    pub(crate) cinematic_end_due: bool,
    /// A cinematic plays (`DAT_00918ea0`, set by `StartCinematic` 005a1cda and cleared by
    /// `FinishCinematic_005a1c33`, `crate::triggers`): no build action works meanwhile
    /// (`EEUGBuildRepair::virtual_29` 0060d7a5), nothing is hurt (006172bc), produced
    /// (00624df8), regenerated (00625b47, 00600664), healed (006636ad) or converted
    /// (005fff1b), no flight time runs (005fe6aa, 005fb0fd) and no victory is judged
    /// (`EEPhysics::Update` 00546c63). Saved (version 132).
    pub(crate) cinematic: bool,
    /// When statistics are recorded (`crate::statistics::Recording`): a session setting and a
    /// load's flag, neither saved.
    pub(crate) recording: crate::statistics::Recording,
    /// The teams that win together (`crate::teams`, `EEWorld+0x9b4`).
    pub(crate) teams: crate::teams::Teams,
    /// The active list (`crate::active`): the last stamp given to a unit or projectile asking
    /// to join, the last stamp that has joined, the unit at the back, how many units have
    /// joined, and how many ask to leave.
    pub(crate) activations: u32,
    pub(crate) joined: u32,
    pub(crate) active_back: u32,
    pub(crate) active_count: u32,
    pub(crate) leaving_count: u32,
    /// The units built this tick that their owners add at its end (`crate::active`).
    pub(crate) added: &'a mut crate::active::Added,
    /// Each player's unit list in the original's order (`crate::owner_lists`).
    pub(crate) owner_lists: &'a mut crate::owner_lists::OwnerLists,
    /// Each player's worker counts per resource (`player+0x9a8`; `crate::behavior::places`):
    /// the citizens holding a place on it, in no particular order. Rebuilt from the units'
    /// places when a game is loaded, as `EEComplexUnit::ResolveReferences` does.
    pub(crate) places: crate::behavior::places::Places,
    /// The contact lists and the tiles' listing stamps (`crate::contacts`).
    pub(crate) contacts: crate::contacts::Pool<'a>,
    /// The production queues' items (`crate::queues`).
    pub(crate) queues: crate::queues::Queues,
    /// The goals waiting behind the units' heads (`crate::goal_queues`).
    pub(crate) goal_queues: &'a mut crate::goal_queues::GoalQueues,
    /// The auto waypoints past those the units' chains keep (`crate::far_waypoints`).
    pub(crate) far_waypoints: &'a mut crate::far_waypoints::FarWaypoints,
    /// The point each player last clicked this tick (`crate::clicked_point`), never kept past
    /// the tick's commands.
    pub(crate) clicks: crate::clicked_point::Clicks,
    /// The tiles the explore goals have tried (`crate::explore_tried`).
    pub(crate) explore_tried: crate::explore_tried::Tried<'a>,
    /// The marks of unreachable targets past each unit's own (`crate::given_up`).
    pub(crate) given_up: crate::given_up::Marks<'a>,
    /// The armies each intelligence file lists (`crate::computer::standing`).
    pub(crate) standing: &'a mut crate::computer::standing::Standing,
    /// The goals behind the heads of goal queues 1 to 3 (`crate::queue_tails`).
    pub(crate) queue_tails: &'a mut crate::queue_tails::Tails,
    /// The waypoints units have past their own (`crate::unit_paths`).
    pub(crate) unit_paths: &'a mut crate::unit_paths::UnitPaths,
    /// The timing probe a benchmark gives (`crate::probe`); it sees nothing of the state.
    pub(crate) probe: Option<crate::probe::Probe>,
    /// The record of the generator's draws for the parity harness (`crate::draws`); off by
    /// default, never read by the simulation.
    pub(crate) draws: crate::draws::Trace,
    /// The derived indexes (`crate::lookup`): ids to slots, and the grid of positions.
    pub(crate) lookups: crate::lookup::Lookups,
    /// The land and water areas (`crate::continents`), derived from the map's tiles.
    pub(crate) continents: &'a mut crate::continents::Continents,
    /// The forests (`crate::forest_areas`), made with the sub-sectors and kept as trees are
    /// used up.
    pub(crate) forests: &'a mut crate::forest_areas::Forests,
    /// The path areas (`crate::path_areas`), made with the sub-sectors and kept by their upkeep.
    pub(crate) path_areas: &'a mut crate::path_areas::PathAreas,
    /// The choke points (`crate::choke_points`), found with the sub-sectors.
    pub(crate) choke_points: &'a mut crate::choke_points::ChokePoints,
    /// The rectangle areas (`crate::rectangle_areas`), listed from the file and measured with
    /// the sub-sectors, and the serial they follow (`crate::record_serials`), 0 where no file's
    /// set-up gave one.
    pub(crate) rectangles: &'a mut crate::rectangle_areas::Rectangles,
    pub(crate) rectangle_base: u32,
    /// The players' orders on selections (`crate::group_move::Moves`): the units of a move and
    /// the free farms of a smart-farmers order listed within a tick, each player's formation and
    /// the groups that last after the order.
    pub(crate) moves: &'a mut crate::group_move::Moves,
    /// The flares sent lately, for the view (`crate::flares`); never saved or hashed.
    pub(crate) flares: crate::flares::Flares,
    /// The alerts raised lately, for the view (`crate::alerts`); never saved or hashed.
    pub(crate) alerts: crate::alerts::Alerts,
    /// The civilization timer (`EEPhysics+0xe3..+0xe5`, `crate::civilization_timer`): its
    /// flags are saved, never hashed.
    pub(crate) civilization_timer: crate::civilization_timer::CivilizationTimer,
    /// The rings orders left at their members' goals lately, for the view
    /// (`crate::order_markers`); never saved or hashed.
    pub(crate) order_markers: crate::order_markers::Markers,
    /// The weapons fired lately, for the view (`crate::strikes`); never saved or hashed.
    pub(crate) strikes: crate::strikes::Strikes,
    /// The graphic effects triggers showed lately, for the view (`crate::shown_graphics`); never
    /// saved or hashed.
    pub(crate) shown_graphics: crate::shown_graphics::ShownGraphics,
    /// Each player's repair sites (`EEPlayer+0x8a4`, `crate::repair_sites`).
    pub(crate) repair_sites: &'a mut crate::repair_sites::RepairSites,
    /// The citizens' build queues past their own sites (`crate::build_spill`) **[port]**.
    pub(crate) build_spill: crate::build_spill::BuildSpill,
    /// Each player's tech nodes' prerequisite bits (`crate::tech_nodes`, statistic 22).
    pub(crate) tech_nodes: &'a mut [crate::tech_nodes::TechNodes; PLAYER_COUNT_MAX],
}

/// Fills each player slot's copy of the class stats from the rules' classes, and hands the
/// copies back.
fn copy_stats<'s>(stats: &'s mut [Class], classes: &[Class]) -> &'s mut [Class] {
    assert_eq!(stats.len(), PLAYER_COUNT_MAX * classes.len(), "a copy per player slot");
    stats.chunks_exact_mut(classes.len().max(1)).for_each(|copy| copy.copy_from_slice(classes));
    assert!(stats.len() % classes.len().max(1) == 0, "whole copies");
    stats
}

impl<'a> World<'a> {
    /// A new game on `map` for `player_count` players, every peer starting from the same
    /// `seed`, with room for `units.len()` units. The seed is the synchronized generator's
    /// state word, stored as it is, as `EEMStartLoading::Execute` (004bee57) stores the
    /// message's seed (`notes/parity.md` 5.4).
    #[allow(
        clippy::large_stack_arrays,
        clippy::too_many_lines,
        reason = "the computer players' groups, built once per game; a field a line"
    )]
    #[allow(clippy::too_many_lines, reason = "one line for each field of the world's state")]
    pub fn new(
        seed: u32,
        player_count: u8,
        map: Map<'a>,
        rules: Rules<'a>,
        storage: crate::units::Storage<'a>,
        stats: &'a mut [Class],
        path: path::Storage<'a>,
    ) -> World<'a> {
        let mut storage = storage;
        let more_units = storage.more.take();
        let (
            units,
            hot,
            cells,
            contacts,
            graph,
            (tables, path_tables, group_tables, (tasks, marks, tried)),
        ) = storage.cleared(rules.classes);
        let groups = &mut group_tables.groups;
        let tasks = crate::computer::tasks::Tasks::over(tasks);
        let crate::world_tables::PathTables { paths, swept, memo, anchors, rosters, passes } =
            path_tables;
        let (memo, passes) = (&*memo, &*passes);
        // The largest tables are the caller's, reset in place (`crate::world_tables`).
        let crate::world_tables::Tables {
            goal_queues,
            far_waypoints,
            repair_sites,
            queue_tails,
            unit_paths,
            unit_swaps,
            gone_bodies,
            path_areas,
            computer_state,
            continents,
            choke_points,
            rectangles,
            gatherers,
            moves,
            forests,
            events,
            tech_nodes,
            records,
            unit_list,
            added,
            owner_lists,
            region_cells,
            given_up,
            standing,
            routes,
            shots,
            remains,
            farm_grounds,
            calamities,
            town_lists,
            personnel,
            centers,
            walls,
            aid,
            combat,
            muster,
            spare,
        } = tables;
        let given_up = crate::given_up::Marks::over(marks, given_up);
        let explore_tried = crate::explore_tried::Tried::over(tried);
        World {
            tick: 0,
            step: crate::time::Step::STANDARD,
            clock: crate::time::Clock::default(),
            area_beat: 0.0,
            wind_yaw: 0.0,
            random: Random::with_state(seed),
            players: Player::starting(player_count),
            pending: Queue::new(),
            map,
            contacts,
            queues: crate::queues::Queues::EMPTY,
            goal_queues,
            far_waypoints,
            clicks: crate::clicked_point::NONE,
            explore_tried,
            given_up,
            standing,
            queue_tails,
            unit_paths,
            unit_swaps,
            gone_bodies,
            rules,
            units,
            more_units,
            hot,
            cell_heads: cells,
            stats: copy_stats(stats, rules.classes),
            unit_count: 0,
            serials: [0; PLAYER_COUNT_MAX],
            keep_alive: [0; PLAYER_COUNT_MAX],
            population_apart: [0; PLAYER_COUNT_MAX],
            path,
            searches: 0,
            paths,
            swept,
            memo,
            anchors,
            rosters,
            passes,
            graph: crate::subsectors::Graph::new(graph.0),
            routes,
            route_nodes: graph.1,
            land_found: crate::computer::land_route::Found::EMPTY,
            tick_draw: 0,
            owed_ticks: (0, crate::time::RATE_STANDARD),
            behaviors: None,
            turrets: None,
            models: None,
            retaliation_range_squared: crate::behavior::RETALIATION_RANGE_SQUARED,
            media_references: [0; crate::media_references::REFERENCE_WORDS],
            shots,
            shot_count: 0,
            remains,
            remains_count: 0,
            leaving: crate::remains::Leaving::NONE,
            farm_grounds,
            air_queues: crate::air_queues::AirQueues::EMPTY,
            air_loaded: crate::traffic_load::AirLoaded::NONE,
            calamities,
            calamity_count: 0,
            calamity_serial: 0,
            swap_log: crate::swap_log::SwapLog::EMPTY,
            environment: crate::environment::Environment::default(),
            animals: crate::herds::Animals::default(),
            herds: crate::herds::Herds::default(),
            patrols: crate::patrol::Patrols::EMPTY,
            town_lists,
            conquest: false,
            wonders_needed: 0,
            population_limit: crate::units::NO_LIMIT,
            game_epochs: None,
            cliff_strandings_off: false,
            repair_draws: [0; PLAYER_COUNT_MAX],
            as_saved: false,
            population_bonus: [0; PLAYER_COUNT_MAX],
            population_tech_bonus: [0; PLAYER_COUNT_MAX],
            disabled: [[0; RESEARCHED_WORDS]; PLAYER_COUNT_MAX],
            editor_techs: [false; PLAYER_COUNT_MAX],
            obsolete: [[0; RESEARCHED_WORDS]; PLAYER_COUNT_MAX],
            opened: [[0; RESEARCHED_WORDS]; PLAYER_COUNT_MAX],
            shut: [[0; RESEARCHED_WORDS]; PLAYER_COUNT_MAX],
            ai_toggles: [AI_TOGGLES_AT_FIRST; PLAYER_COUNT_MAX],
            population_target: [None; PLAYER_COUNT_MAX],
            ai_variables: crate::computer::variables::Variables::EMPTY,
            scenario_orders: crate::computer::scenario_ai::Orders::EMPTY,
            tasks,
            combat,
            asked: crate::participants::Asked::Pass,
            swept_taken: u32::MAX,
            answer_kit: None,
            hooked: false,
            thinking: false,
            gained_thinking: 0,
            unanswered: u32::MAX,
            commanded: false,
            intelligence: [[intelligence::File::default(); PLAYER_COUNT_MAX]; PLAYER_COUNT_MAX],
            groups,
            aid,
            research: [crate::computer::research::Research::default(); PLAYER_COUNT_MAX],
            centers,
            muster: core::slice::from_mut(muster),
            spare: Some(spare),
            walls,
            gatherers,
            records,
            unit_list,
            region_cells,
            computer_state,
            personnel,
            local_inputs: crate::local_input::LocalInputs::default(),
            local_player: None,
            cheats_listed: 0,
            tech_sounds: crate::tech_sound::Outbox::default(),
            sees_all: 0,
            sight_off: WORLD_SIGHT_OFF,
            civilization_points: [0; PLAYER_COUNT_MAX],
            civilizations: crate::civilization_purchase::Civilizations::default(),
            civilization_categories: &[],
            variables: [[0; VARIABLE_COUNT]; PLAYER_COUNT_MAX],
            chat: crate::chat::Line::EMPTY,
            sun: crate::day::SUN_START,
            options: crate::world_options::WorldOptions::START,
            scenario_game: false,
            day_cycle: false,
            handicap_level: 1,
            players_in_use: player_count,
            left_before_load: 0,
            computer_kinds: !1,
            seated: 0,
            replaced: 0,
            gather_factor: 1.0,
            variant: crate::variant::Variant::NEUTRAL,
            starting_epochs: [0; PLAYER_COUNT_MAX],
            highest_epochs: [crate::techs::EPOCH_COUNT - 1; PLAYER_COUNT_MAX],
            wonder_gaps: [1; PLAYER_COUNT_MAX],
            conversion_susceptibility: [1.0; PLAYER_COUNT_MAX],
            wonder_powers: [crate::wonders::Powers::default(); PLAYER_COUNT_MAX],
            events,
            elevation_bonus: [0.0; PLAYER_COUNT_MAX],
            wars: [crate::war::War::default(); PLAYER_COUNT_MAX],
            over: false,
            cinematic_end_due: false,
            cinematic: false,
            recording: crate::statistics::Recording::default(),
            teams: crate::teams::Teams::EMPTY,
            activations: 0,
            joined: 0,
            active_back: crate::active::NONE,
            active_count: 0,
            leaving_count: 0,
            added,
            owner_lists,
            places: crate::behavior::places::Places::EMPTY,
            probe: None,
            draws: crate::draws::Trace::OFF,
            lookups: crate::lookup::Lookups::EMPTY,
            continents,
            forests,
            path_areas,
            choke_points,
            rectangles,
            rectangle_base: 0,
            moves,
            flares: crate::flares::Flares::default(),
            alerts: crate::alerts::Alerts::default(),
            civilization_timer: crate::civilization_timer::CivilizationTimer::default(),
            order_markers: crate::order_markers::Markers::default(),
            strikes: crate::strikes::Strikes::default(),
            shown_graphics: crate::shown_graphics::ShownGraphics::default(),
            repair_sites,
            build_spill: crate::build_spill::BuildSpill::EMPTY,
            tech_nodes,
        }
        .analyzed(player_count)
    }

    /// The new world once its map is analysed (`World::analyze_map`), as the original analyses
    /// a map when it is made or loaded.
    fn analyzed(mut self, player_count: u8) -> World<'a> {
        assert!(player_count >= 1 && usize::from(player_count) <= PLAYER_COUNT_MAX);
        self.analyze_map();
        assert_eq!(self.players.iter().filter(|p| p.present).count(), usize::from(player_count));
        self
    }

    /// Gives the world the unit AI scripts and stances: from now on, units of classes whose
    /// script the port runs follow it (`crate::behavior`), those already spawned included.
    pub fn set_behaviors(&mut self, behaviors: crate::behavior::Behaviors<'a>) {
        assert!(self.behaviors.is_none(), "behaviors are given once, before play");
        self.behaviors = Some(behaviors);
        for index in 0..self.unit_count {
            if self.units[crate::map::index(index)].alive && self.scripted(index) {
                let first = self.initial_action(&self.units[crate::map::index(index)]);
                self.units[crate::map::index(index)].action = first;
                // Standing, as a spawned unit starts (`World::spawn`).
                self.units[crate::map::index(index)].physics = crate::behavior::Physics::Stand;
            }
        }
        assert!(self.behaviors.is_some());
    }

    pub fn tick(&self) -> u32 {
        assert!(self.tick <= TICK_MAX);
        assert!(crate::map::index(self.unit_count) <= self.units.len());
        self.tick
    }

    pub(crate) fn player_state(&self, player: u8) -> &Player {
        assert!(usize::from(player) < PLAYER_COUNT_MAX);
        &self.players[usize::from(player)]
    }

    pub(crate) fn player_state_mut(&mut self, player: u8) -> &mut Player {
        assert!(usize::from(player) < PLAYER_COUNT_MAX);
        &mut self.players[usize::from(player)]
    }

    /// Whether `player` is at war with `other`.
    pub fn at_war(&self, player: u8, other: u8) -> bool {
        assert!(usize::from(other) < PLAYER_COUNT_MAX);
        let war = self.player_state(player).enemies >> other & 1 == 1;
        assert!(!war || player != other, "nobody is at war with itself");
        war
    }

    /// Sets whether `player` is at war with `other`, as a scenario's diplomacy starts it
    /// (`EEPlayer::SetDiplomaticStanceToward` 0055b8e1). When that makes or ends peace both
    /// ways, the two players' units stop seeing and see again around the change, so their
    /// shared sight follows it (`crate::sharing`). Otherwise, with `player` holding wonder
    /// power 5, `other`'s buildings alone do (0055b946, 0055ba73), and with neither nothing
    /// does.
    pub fn set_war(&mut self, player: u8, other: u8, war: bool) {
        assert!(usize::from(other) < PLAYER_COUNT_MAX);
        // The stance it has already changes nothing (0055b911).
        if self.at_war(player, other) == (war && player != other) {
            return;
        }
        assert_ne!(player, other, "nobody changes toward itself");
        let opposed = self.at_war(other, player);
        let sighted = self.sight_on(player) && self.sight_on(other);
        let mut change = |world: &mut Self| world.set_war_unseen(player, other, war);
        if sighted && !opposed {
            // Peace made mutual hides and shows both players' attacks (0055b9b3 to 0055ba4a).
            self.resharing([player, other].into_iter(), !war, &mut change);
        } else if sighted && self.wonder_powers[usize::from(player)].listed[2] > 0 {
            self.relending(other, &mut change);
        } else {
            change(self);
        }
        assert_eq!(self.at_war(other, player), opposed, "the other's own stance stands");
        assert_eq!(self.at_war(player, other), war && player != other);
    }

    /// [`World::set_war`] with no sight withdrawn or laid round it: a stance change touching the
    /// world's slot, whose sight is off (`+0x466`, `SetDiplomaticStanceToward` 0055b8e1).
    pub(crate) fn set_war_unseen(&mut self, player: u8, other: u8, war: bool) {
        assert!(usize::from(other) < PLAYER_COUNT_MAX && usize::from(player) < PLAYER_COUNT_MAX);
        let enemies = &mut self.player_state_mut(player).enemies;
        *enemies =
            if war && player != other { *enemies | 1 << other } else { *enemies & !(1 << other) };
        assert_eq!(self.at_war(player, other), war && player != other);
    }

    /// Sets a player's stockpile, as a scenario starts it.
    pub fn set_stockpile(&mut self, player: u8, stockpile: [i32; STOCKPILE_SLOTS]) {
        let slot = &mut self.players[usize::from(player)];
        assert!(slot.present, "only players in the game have stockpiles");
        slot.stockpile = stockpile;
        assert_eq!(self.players[usize::from(player)].stockpile, stockpile);
    }

    /// Sets a player's epoch, as a scenario starts it.
    pub fn set_epoch(&mut self, player: u8, epoch: u8) {
        assert!(epoch < crate::techs::EPOCH_COUNT, "epochs run 0 to 13");
        let slot = &mut self.players[usize::from(player)];
        assert!(slot.present, "only players in the game have epochs");
        slot.epoch = epoch;
    }

    /// Makes the game one of `count` players, the world's slot among them: slots past the last
    /// join as a new game's do, or leave. For a save of before version 298 alone
    /// (`crate::save`), whose record then says what each player is.
    pub(crate) fn set_player_slots(&mut self, count: u8) {
        assert!((1..=PLAYER_COUNT_MAX).contains(&usize::from(count)), "the world at least");
        let held = usize::from(self.player_count());
        let fresh = Player::starting(count);
        self.players[held.min(usize::from(count))..]
            .copy_from_slice(&fresh[held.min(usize::from(count))..]);
        assert_eq!(self.player_count(), count, "as many as asked");
    }

    /// The players in the game, the world's slot 0 included.
    pub fn player_count(&self) -> u8 {
        let count = self.players.iter().filter(|p| p.present).count();
        assert!((1..=PLAYER_COUNT_MAX).contains(&count));
        assert!(self.players[0].present, "the world's slot is always in the game");
        u8::try_from(count).expect("at most PLAYER_COUNT_MAX")
    }

    /// A draw in `0..bound` from the synchronized generator, which every rule that draws
    /// shares, so the order of draws is part of the simulation: `FUN_005531c2(0, bound − 1)`,
    /// the game's index pick (shuffles, `FUN_0042f2cc`, take it the same way).
    #[track_caller]
    pub(crate) fn random_below(&mut self, bound: u32) -> u32 {
        assert!(bound > 0);
        assert!(bound - 1 <= RANDOM_INTEGER_MAX, "spans the generator's f32 draw keeps exact");
        let high = i32::try_from(bound - 1).expect("checked above");
        let drawn = u32::try_from(self.random.integer_stored(0, high)).expect("not negative");
        self.traced(core::panic::Location::caller());
        assert!(drawn < bound);
        drawn
    }

    /// A draw whose value nobody reads: the generator moves on as [`World::random_below`]
    /// leaves it.
    #[track_caller]
    pub(crate) fn random_passed(&mut self) {
        let before = self.random.state();
        let after = self.random.next_in_series();
        self.traced(core::panic::Location::caller());
        assert_eq!(after, self.random.state(), "one draw from {before}");
    }

    /// An integer in `low..=high` from the synchronized generator (`FUN_005531c2`).
    #[track_caller]
    pub(crate) fn random_integer(&mut self, low: u32, high: u32) -> u32 {
        assert!(low <= high, "a range runs upward");
        assert!(high <= RANDOM_INTEGER_MAX, "spans the generator's f32 draw keeps exact");
        let (from, to) = (i32::try_from(low).expect("small"), i32::try_from(high).expect("small"));
        let drawn = u32::try_from(self.random.integer_stored(from, to)).expect("not negative");
        self.traced(core::panic::Location::caller());
        assert!((low..=high).contains(&drawn));
        drawn
    }

    /// A fraction in `[0, 1)` from the synchronized generator as `URandom::Generate` returns it,
    /// unstored on the x87 stack: what the original compares against its chances (`fcomp dword`
    /// right after the call, as most of its callers do) or computes with before a store
    /// (`notes/parity.md` 5.4).
    #[track_caller]
    pub(crate) fn random_quotient(&mut self) -> crate::scalar::X87 {
        let drawn = self.random.quotient();
        self.traced(core::panic::Location::caller());
        assert!((0.0..1.0).contains(&drawn.double()), "a fraction");
        drawn
    }

    /// [`World::random_quotient`] stored as `f32`, for the callers that store the draw before
    /// using it (`fstp dword` right after the call); the top 64 states round to 1.0.
    #[track_caller]
    pub(crate) fn random_fraction(&mut self) -> f32 {
        let drawn = self.random.generate();
        self.traced(core::panic::Location::caller());
        assert!((0.0..=1.0).contains(&drawn), "a fraction");
        assert!(drawn.is_finite());
        drawn
    }

    /// A float between `low` and `high` from the synchronized generator (`FUN_005531a8`).
    #[track_caller]
    pub(crate) fn random_range(&mut self, low: f32, high: f32) -> f32 {
        assert!(low.is_finite() && high.is_finite(), "finite bounds");
        let drawn = self.random.range(low, high);
        self.traced(core::panic::Location::caller());
        assert!(drawn >= low.min(high) && drawn <= low.max(high), "inside the range");
        drawn
    }

    /// [`World::random_range`] left unrounded, for a rule that computes with it before
    /// storing it.
    #[track_caller]
    pub(crate) fn random_range_unrounded(&mut self, low: f32, high: f32) -> crate::scalar::X87 {
        let drawn = self.random.range_unrounded(low, high);
        self.traced(core::panic::Location::caller());
        assert!(drawn >= low.min(high) && drawn <= low.max(high), "inside the range");
        assert!(drawn.double().is_finite(), "a finite draw");
        drawn
    }

    /// The map and the synchronized generator together, for an engine draw over a point set
    /// (`rts_engine::points::random_point`), whose layout the map's labels may give.
    #[track_caller]
    pub(crate) fn map_and_random(&mut self) -> (&Map<'a>, &mut Random) {
        assert!(self.map.side() > 0, "a map");
        self.draws.lend(core::panic::Location::caller(), self.random.state());
        (&self.map, &mut self.random)
    }

    /// The wind's draw, two of a tick's (`EEPhysics::UpdateWindAndSun_00547b6b`): its yaw walks
    /// at random by `(2u − 1) · 0.005` a game millisecond (`DAT_0082cbc8`).
    fn turn_wind(&mut self) {
        let before = self.random.state();
        // On the x87 stack from the unstored draw to the one store (00547c0f..00547c24).
        let drawn = self.random_quotient();
        let walk = (drawn + drawn - 1.0) * self.step.milliseconds * WIND_TURN;
        self.wind_yaw = (walk + self.wind_yaw).store();
        assert_ne!(self.random.state(), before, "one draw");
        assert!(self.wind_yaw.is_finite(), "a bearing");
    }

    /// The wind's bearing, radians about the vertical (`DAT_00918e78`). Nothing in the simulation
    /// reads it, so it is neither saved nor in the checksum: it blows the view's smoke and drops.
    pub fn wind_yaw(&self) -> f32 {
        assert!(self.wind_yaw.is_finite(), "a bearing");
        self.wind_yaw
    }

    /// Tells the draw record, if on, that `location` just drew once.
    fn traced(&mut self, location: &'static core::panic::Location<'static>) {
        if self.draws.on() {
            self.draws.record(location, self.tick, self.random.state());
        }
    }

    /// Turns the record of the generator's draws on or off, cleared (`crate::draws`).
    pub fn trace_draws(&mut self, on: bool) {
        let state = self.random.state();
        self.draws.set(on, state);
        assert_eq!(self.random.state(), state, "tracing changes no state");
    }

    /// The draws recorded since the record was last cleared, untracked ones accounted for, and
    /// the count dropped past its end; then clears it.
    pub fn take_draws(&mut self, into: &mut [crate::draws::Draw]) -> (u32, u32) {
        let state = self.random.state();
        self.draws.settle(state);
        let kept = self.draws.kept();
        let count = kept.len().min(into.len());
        into[..count].copy_from_slice(&kept[..count]);
        let dropped = self.draws.dropped();
        self.draws.clear(state);
        assert_eq!(self.random.state(), state, "tracing changes no state");
        (u32::try_from(count).expect("bounded by DRAWS_MAX"), dropped)
    }

    /// The synchronized generator's state word (`EEPhysics + 0x18`).
    pub fn random_state(&self) -> u32 {
        self.random.state()
    }

    /// One amount through the player's cost hook (slot 27, `+0x6c`): the identity for a player
    /// no computer plays (`004a0229`); for a computer player (`AdjustCost` 00430fbd,
    /// disassembled), with the Cheat toggle on, the cost reduction `fimul` the amount, stored as
    /// `f32` and rounded by `fistp`, then held at 0 and above, Cheat or not.
    pub(crate) fn adjust_cost(&self, player: u8, amount: i32) -> i32 {
        let Some(reduction) =
            self.computer_state.cost_reduction.get(usize::from(player)).copied().flatten()
        else {
            return amount;
        };
        let adjusted = if self.ai_toggle(player, AI_CHEAT) {
            let product = (reduction * crate::scalar::X87::load_double(f64::from(amount))).store();
            crate::scalar::X87::load(product).round()
        } else {
            amount
        };
        assert!(reduction.double().is_finite(), "a finite reduction");
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player slot");
        adjusted.max(0)
    }

    /// Every resource of `costs` through the player's cost hook ([`World::adjust_cost`]), as
    /// paying, testing and refunding a price each do (`PayCost` 0055be2c, `CanAfford` 00556faa,
    /// `RefundCost` 005546f5).
    pub(crate) fn adjusted(
        &self,
        player: u8,
        costs: &[i32; STOCKPILE_SLOTS],
    ) -> [i32; STOCKPILE_SLOTS] {
        if self.computer_state.cost_reduction.get(usize::from(player)).copied().flatten().is_none()
        {
            return *costs;
        }
        let mut adjusted = *costs;
        for cost in &mut adjusted[2..] {
            *cost = self.adjust_cost(player, *cost);
        }
        assert!(adjusted.iter().skip(2).all(|c| *c >= 0), "held at 0 and above");
        assert_eq!(adjusted[..2], costs[..2], "slots 0 and 1 hold no resource");
        adjusted
    }

    /// Takes a tech's costs from a player's stockpile if it can pay them all; false if not. Each
    /// amount passes the player's cost hook first ([`World::adjusted`]).
    pub(crate) fn pay(&mut self, player: u8, costs: &[i32; STOCKPILE_SLOTS]) -> bool {
        assert!(self.players[usize::from(player)].present, "only players in the game pay");
        let costs = &self.adjusted(player, costs);
        let stockpile = &mut self.players[usize::from(player)].stockpile;
        if stockpile.iter().zip(costs).any(|(have, cost)| have < cost) {
            return false;
        }
        for (have, cost) in stockpile.iter_mut().zip(costs) {
            *have -= cost;
        }
        assert!(stockpile.iter().zip(costs).all(|(have, cost)| *cost == 0 || *have >= 0));
        true
    }

    /// Adds `amount` of resource type `kind` to a player's stockpile, as the player's slot 18
    /// does (004a0215, an `int` add with no cap); a computer player's (0042f783) also takes it
    /// off its demand.
    pub(crate) fn credit(&mut self, player: u8, kind: usize, amount: i32) {
        assert!((2..STOCKPILE_SLOTS).contains(&kind), "food, wood, stone, gold or iron");
        let slot = &mut self.players[usize::from(player)].stockpile[kind];
        let before = *slot;
        *slot = slot.wrapping_add(amount);
        assert_eq!(slot.wrapping_sub(before), amount, "added");
        self.income_demand(player, kind, amount);
    }

    /// Gives `player` back a price (below 0 for a wonder far ahead), each resource as [`World::credit`] adds it (`RefundCost`
    /// 005546f5 and `RefundUpgrade` 0055473f, which call slot 18 for each).
    pub(crate) fn give_back(&mut self, player: u8, price: &[i32; STOCKPILE_SLOTS]) {
        assert!(self.players[usize::from(player)].present, "a player in the game");
        for (kind, amount) in price.iter().enumerate().skip(2) {
            self.credit(player, kind, *amount);
        }
    }

    /// A citizen's delivery of `amount` of resource type `kind` (`DeliverResources` 0062f4d3):
    /// credited, and counted in the player's gathered statistic for that resource.
    pub(crate) fn credit_delivery(&mut self, player: u8, kind: u8, amount: i32) {
        assert!((2..=6).contains(&kind), "food, wood, stone, gold or iron");
        assert!(amount >= 0, "a delivery never takes");
        self.credit(player, usize::from(kind), amount);
        let id = crate::statistics::GATHERED[usize::from(kind - 2)];
        self.raise_statistic(player, id, amount.unsigned_abs());
    }

    pub fn player(&self, player: u8) -> Option<&Player> {
        let found = self.players.get(usize::from(player)).filter(|p| p.present);
        assert!(found.is_none_or(|p| p.present));
        assert!(found.is_none_or(|p| p.epoch < crate::techs::EPOCH_COUNT), "epochs run 0 to 13");
        found
    }

    /// Accepts a command for the current tick or later.
    pub fn submit(&mut self, command: Command) -> Result<(), Rejected> {
        if self.player(command.player).is_none() {
            return Err(Rejected::NoSuchPlayer);
        }
        let before = self.pending.len();
        assert!(self.tick <= TICK_MAX);
        self.pending.insert(command, self.tick)?;
        assert_eq!(self.pending.len(), before + 1);
        Ok(())
    }

    /// Applies the current tick's commands, in order, and advances one tick, with no computer
    /// players or triggers: [`World::step_with`] runs them in their place in the tick.
    pub fn step(&mut self) {
        let before = self.tick;
        assert!(before < TICK_MAX, "the clock has room");
        self.step_with(&mut |_| {});
        assert_eq!(self.tick, before + 1, "a step is a tick");
    }

    /// Applies the current tick's commands, in order, and advances one tick, calling `players`
    /// where the original runs its computer player and its triggers: after the units and the
    /// calamities, before the victory check (`notes/parity.md` 5.2), and where the tick needs
    /// their answers before it goes on: `crate::participants` is the hook's contract. The
    /// queue's capacity bounds how many commands one tick can apply.
    ///
    /// While the ticks the file owes last ([`World::set_owed_ticks`]) each step is one of them.
    pub fn step_with(&mut self, players: &mut dyn FnMut(&mut World<'a>)) {
        let before = self.tick;
        if self.owed_ticks.0 > 0 {
            self.step_owed(players);
        } else {
            self.step_granted(players);
        }
        assert_eq!(self.tick, before + 1, "a step is a tick");
    }

    /// One physics tick, however it was granted ([`World::step_with`]).
    pub(crate) fn step_granted(&mut self, players: &mut dyn FnMut(&mut World<'a>)) {
        assert!(self.tick < TICK_MAX, "games end long before the clock would wrap");
        let pending_before = self.pending.len();
        use crate::probe::Section;
        // The communications tick's commands run before the physics tick, on the clock as the
        // last tick left it (`crate::communications`).
        self.begin_commands(players);
        self.mark(Section::Commands, true);
        for _ in 0..crate::command::PENDING_COMMANDS_MAX {
            let Some(command) = self.pending.pop_for(self.tick) else { break };
            self.apply(command);
            // A flare, or a unit a command kills, is answered as the command runs.
            self.answer_now(players);
        }
        self.clicks = crate::clicked_point::NONE;
        self.mark(Section::Commands, false);
        self.commanded = false;
        assert!(self.pending.len() <= pending_before, "commands are only taken");
        // The clock advances first: everything in tick `k` reads `k + 1` ticks of time, and
        // the game clock one step (`EEPhysics::Update` 00546c63).
        self.tick += 1;
        self.clock.advance(&self.step);
        let state_before = self.random.state();
        // The tick's draw (`EEPhysics::Update` 00546c63), stored and rounded into `+0xb0`.
        let drawn = crate::scalar::round_ties_even(self.random_fraction());
        self.tick_draw = u8::try_from(drawn).expect("a fraction rounds to 0 or 1");
        // Once the game has ended the tick is over here, after its draw: the physics' stop
        // flag (`+0xe6`, set by `EEPhysics::EndGame_00545d2a`) holds everything after it. A
        // communications tick's commands still run.
        if self.over {
            self.added.ticking = false;
            return;
        }
        // Then the units asked to join or leave the active list during the last tick do.
        self.flush_activations();
        assert_eq!(self.joined, self.activations, "everyone waiting joined");
        // The game is under way: from now on animals placed join herds (`crate::births`).
        self.start_herds();
        // The civilization timer, while it runs (`FUN_0054778a`, `crate::civilization_timer`).
        self.update_civilization_timer();
        // The sun moves first (`crate::day`), then the wind (`UpdateWindAndSun_00547b6b`).
        self.advance_sun();
        self.turn_wind();
        assert_ne!(self.random.state(), state_before, "two draws every tick");
        // Then the environment, when the weather is on and its time has come (`00547f25`).
        self.update_environment();
        // The path manager runs its waiting searches before the units move.
        self.mark(Section::Pathing, true);
        self.update_paths();
        self.mark(Section::Pathing, false);
        // The sweep hands its units to their players as it runs (slot 43, 0043f4ed).
        self.answer_now(players);
        // Area effects, the players' upkeep (upgrades) and the active units back to front,
        // projectiles among them; then calamities, the computer player and the triggers, and
        // last the victory check (`notes/parity.md` 5.2).
        self.mark(Section::Units, true);
        self.update_units(players);
        // The effects follow the units (`EEEffectManager::Update_004fc94e`).
        self.sway_farms();
        self.update_calamities();
        self.answer_now(players);
        self.mark(Section::Units, false);
        self.pass_players(players);
        // What the triggers killed after the computer players stepped is answered here.
        self.answer_now(players);
        self.judge();
        self.flush_additions();
        self.update_fog_images();
        self.added.ticking = false;
        assert!(self.tick <= TICK_MAX);
    }

    /// `FlushPlacementsReplacementsAndDeletions_00545c8f`, a tick's end (00546e12) and also the
    /// end of a replant order (`EEMReplantFarms::Execute` 004bb6c5, 004bb70a): the world places
    /// the units made since the last one on its list and their tiles
    /// (`RTSWorld::FlushQueuedPlacements` 0053b8ac, `crate::unit_list`), every player adds the
    /// units it built and held back (`crate::active`), the swaps repoint what named the units
    /// replaced (`crate::unit_swaps`), and every player empties its deletion list, in index
    /// order (`EEPlayer::DeleteQueuedUnits` 0055f947).
    pub(crate) fn flush_additions(&mut self) {
        self.place_queued_units();
        // Whatever is made from here on waits for the next flush to be placed.
        self.town_lists.flush_serials = self.serials;
        self.add_pending_units();
        // The animals among them have joined herds as they were added; one put down between
        // ticks may still wait (`crate::births`), until the first tick starts the herds.
        if self.herds.live {
            self.join_waiting_animals();
        }
        let ticking = core::mem::replace(&mut self.added.ticking, false);
        self.apply_unit_swaps();
        self.delete_queued();
        self.town_lists.flush_serials = [u32::MAX; PLAYER_COUNT_MAX];
        // Each player's deletions end with its emptied groups' (`FinishActiveGroups` 00559515).
        self.finish_groups();
        self.added.ticking = ticking;
        assert_eq!(self.added.count, 0, "every unit made is its player's");
        assert!(self.unit_list.waiting().next().is_none(), "every unit placed");
    }

    /// A member of an order on the selection: its plain order, then the member's draws;
    /// whether `command` was one.
    fn apply_member(&mut self, command: Command) -> bool {
        let Action::Member { order, unit, a, b, marks } = command.action else { return false };
        // The orders run on their list give no plain order before the last member.
        if crate::selection_orders::runs_on_list(order) {
            self.order_listed_member(command);
            return true;
        }
        // An unload, load or garrison member has no plain order: its last runs the order on the
        // list.
        let listed = [UNLOAD, crate::group_load::LOAD, crate::group_load::GARRISON];
        let plain =
            crate::group_move::member(order, unit, (a, b)).filter(|_| !listed.contains(&order));
        if let Some(plain) = plain {
            self.apply(Command { action: plain, ..command });
        }
        self.order_member(command.player, (order, unit), (a, b), marks);
        assert!(!matches!(plain, Some(Action::Member { .. })), "one level");
        assert!(matches!(command.action, Action::Member { .. }), "a member");
        true
    }

    pub(crate) fn apply(&mut self, command: Command) {
        assert!(usize::from(command.player) < PLAYER_COUNT_MAX, "a sender in a slot");
        // `EEMLoadTransport::Execute` (004b9446) does nothing for a sender with an empty
        // selection (`GetGroupLeader_004039d7` at 004b94d0), a named passenger's load too: the
        // unit stays in its group and keeps its goal.
        let load = matches!(command.action, Action::Load { .. });
        if load && self.selection_leader(command.player).is_none() {
            return;
        }
        self.apply_order(command);
    }

    /// [`World::apply`] past what a message's sender must have selected, which the goal of a
    /// loaded unit ([`World::resume_order`]) has no need of.
    fn apply_order(&mut self, command: Command) {
        assert_eq!(command.tick, self.tick);
        let player = command.player;
        // `PlayerLeft_00530bf8` takes the leaver's network number (`+0x464`), so every message
        // of its still to run finds no player (`FindPlayerByNumber_0052e6ef`) and does nothing.
        if self.players[usize::from(player)].resigned || self.apply_member(command) {
            return;
        }
        // A shift-queued order is its plain action appended behind a scripted unit's goal; a
        // unit with no goal takes it as the plain order (`EEActiveGroup::DispatchGoal`).
        let (action, queued) = command.action.queued().unwrap_or((command.action, false));
        self.group_leave_for(player, action);
        self.apply_plain(player, (action, queued));
        assert!(!matches!(action, Action::Queue { .. }), "applied as its plain action");
    }

    /// A plain order, shift-queued with `queued`: [`World::apply`] past the group its unit
    /// leaves, and what `EEActiveGroup::DispatchGoal` (005dd463) gives each member of the group
    /// the order built, which stays in it ([`World::dispatch_member`]).
    pub(crate) fn apply_plain(&mut self, player: u8, (action, queued): (Action, bool)) {
        let appends = self.appends(player, action, queued);
        self.leave_for(player, action, appends);
        assert!(self.players[usize::from(player)].present, "submit rejects absent players");
        assert!(!matches!(action, Action::Queue { .. }), "applied as its plain action");
        match action {
            Action::Resign => self.resign(player),
            Action::Concede => self.concede(player),
            Action::Chat { line } => self.order_chat(player, line),
            Action::GroupMove { unit, x, y, yaw, settings } => {
                self.order_group_member(player, unit, (x, y, yaw), settings);
            }
            Action::BuildWall { unit, start, end, tech, marks } => {
                self.order_wall_member(player, unit, (start, end, tech), marks);
            }
            Action::Move { .. } | Action::Attack { .. } | Action::Gather { .. } => {
                self.apply_queueable(player, action, appends);
            }
            Action::Construct { .. } | Action::AttackGround { .. } if appends => {
                self.apply_queueable(player, action, appends);
            }
            Action::MoveAt { unit, goal, pace } => self.order_move_at(player, unit, goal, pace),
            Action::Train { building, class } => self.order_train(player, building, class),
            Action::Research { building, tech } => self.order_research(player, building, tech),
            Action::Build { unit, class, tile } => {
                self.command_build(player, unit, (class, tile), appends);
            }
            Action::Construct { unit, target } => {
                self.set_pace(player, unit, 0);
                self.order_construct(player, unit, target);
            }
            Action::SetStance { other, war } => self.order_stance(player, other, war),
            Action::Cast { unit, tech, tile } => self.order_cast(player, unit, tech, tile),
            Action::CastOn { .. } => self.apply_unit_order(player, action),
            Action::Garrison { unit, container } => self.order_garrison(player, unit, container),
            Action::SetRally { .. } | Action::ReturnToBase { .. } | Action::SmartFarmers { .. } => {
                self.apply_flagged(player, action, queued);
            }
            Action::Explore { unit }
            | Action::AttackGround { unit, .. }
            | Action::Patrol { unit, .. }
            | Action::Load { unit, .. }
            | Action::Unload { transport: unit, .. }
            | Action::Stop { unit }
            | Action::Heal { unit, .. }
            | Action::DropOff { unit, .. } => {
                self.set_pace(player, unit, 0);
                self.apply_unit_order(player, action);
            }
            Action::Tribute { .. }
            | Action::AddRemoveResources { .. }
            | Action::Select { .. }
            | Action::Unselect { .. }
            | Action::SortSelection { .. }
            | Action::GroupFormation { .. }
            | Action::AirportCommand { .. }
            | Action::SetBehavior { .. }
            | Action::Dequeue { .. }
            | Action::Delete { .. }
            | Action::Improve { .. }
            | Action::Unimprove { .. }
            | Action::Lock { .. }
            | Action::Replant { .. }
            | Action::Disband { .. }
            | Action::SelfDestruct { .. }
            | Action::ClearAirport { .. }
            | Action::IncrementRallyTimer { .. }
            | Action::Scramble { .. }
            | Action::UnloadPassenger { .. }
            | Action::CancelProduction { .. }
            | Action::Flare { .. }
            | Action::AttackPlayers { .. }
            | Action::GameSpeed { .. }
            | Action::BuildGate { .. }
            | Action::ReportStatistics { .. }
            | Action::ClickPoint { .. }
            | Action::Gesture { .. }
            | Action::ShiftMode { .. }
            | Action::Produce { .. }
            | Action::Unproduce { .. }
            | Action::PlaceBuilding { .. }
            | Action::DeleteLeader
            | Action::GameSaved
            | Action::Cheat { .. }
            | Action::IncrementEpoch
            | Action::ToggleWorldVisible
            | Action::CivilizationTimerExpired { .. }
            | Action::CivilizationPurchase { .. }
            | Action::CivilizationRequest { .. } => {
                self.apply_player_action(player, action);
            }
            Action::Queue { .. } | Action::Member { .. } => unreachable!("applied as plain orders"),
        }
    }

    /// What the ordered unit leaves before its order: its errand with a transport, which an
    /// appended order keeps.
    fn leave_for(&mut self, player: u8, action: Action, appends: bool) {
        // Whoever of the selection casts drops its own (`World::order_cast`).
        let cast = matches!(action, Action::Cast { .. } | Action::CastOn { .. });
        if let Some(unit) = action.ordered_unit().filter(|_| !appends && !cast) {
            self.drop_errand(player, unit);
        }
        assert!(self.players[usize::from(player)].present, "orders come from players");
        assert!(!matches!(action, Action::Queue { .. }), "a plain order");
    }

    /// Whether a queued order appends: behind a scripted unit's head goal for the group
    /// actions, to a scripted citizen's build queue for a placed building whatever its goal;
    /// return to base and the rally read their flag themselves.
    fn appends(&self, player: u8, action: Action, queued: bool) -> bool {
        let appends = match action {
            Action::Build { unit, .. } => queued && self.scripted_unit(player, unit),
            Action::ReturnToBase { .. } | Action::SetRally { .. } => false,
            _ => queued && action.ordered_unit().is_some_and(|u| self.heads_goal(player, u)),
        };
        assert!(queued || !appends, "only a queued order appends");
        appends
    }

    /// The orders whose own `Execute` reads the shift flag (`queued`): a rally point,
    /// return to base; and smart farmers, whose flag is never read.
    fn apply_flagged(&mut self, player: u8, action: Action, queued: bool) {
        match action {
            Action::SetRally { building, tile, target } => {
                self.order_rally(player, building, (tile, target), queued);
            }
            Action::ReturnToBase { unit, airport } => {
                self.order_return_to_base(player, unit, airport, queued);
            }
            Action::SmartFarmers { unit, granary, first } => {
                assert!(!queued, "smart farmers has no queued form");
                self.order_smart_farmers(player, unit, granary, first);
            }
            _ => unreachable!("only the orders that read their flag"),
        }
        assert!(self.players[usize::from(player)].present, "orders come from players");
    }

    /// An order a player can shift-queue (`crate::command::Queued`), appended behind the unit's
    /// goal with `appends`; a plain one also sets the unit's own pace.
    fn apply_queueable(&mut self, player: u8, action: Action, appends: bool) {
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player slot");
        let unit = action.ordered_unit().expect("an order for a unit");
        if !appends {
            self.set_pace(player, unit, 0);
        }
        match action {
            Action::Move { goal, .. } => self.order_move_queued(player, unit, goal, appends),
            Action::Attack { target, .. } => {
                self.order_attack_queued(player, unit, target, appends);
            }
            Action::Gather { target, .. } => {
                self.order_gather_queued(player, unit, target, appends);
            }
            Action::Construct { target, .. } => {
                self.order_construct_queued(player, unit, target);
            }
            Action::AttackGround { tile, .. } => {
                self.order_attack_ground_queued(player, unit, tile, appends);
            }
            _ => unreachable!("only the queueable orders"),
        }
        assert!(!matches!(action, Action::Construct { .. }) || appends, "a plain build elsewhere");
    }

    /// Player `slot` leaves the game (`EEWorld::PlayerLeft_00530bf8`): a player still in is
    /// marked as having left before it was beaten (`+0xb44`, the port's `resigned`), then it
    /// leaves every team it is on (`FUN_00530c2f`) and is marked out (`FUN_00531233`, `+0x467`).
    /// A player already out keeps its standing: a winner who leaves is no loser, and one
    /// conquered first did not resign. Unlike going out by `MarkPlayerOut`, leaving neither
    /// stamps the out time, gives the whole map's sight nor ends a cinematic. Its network slot
    /// (`+0x464` set to 0xff) is the lockstep's.
    pub(crate) fn resign(&mut self, slot: u8) {
        let out_before = self.out(slot);
        let player = &mut self.players[usize::from(slot)];
        assert!(player.present, "only a player in the game resigns");
        if !out_before {
            player.resigned = true;
            player.defeated = true;
        }
        self.drop_from_teams(slot);
        assert!(self.out(slot), "out once it has left");
        assert!(out_before || self.players[usize::from(slot)].resigned, "left before beaten");
    }

    /// Player `slot`'s person comes back to a game resumed from a save made after they had left
    /// ([`World::resign`]): in again, on the teams its stances make. One who was beaten,
    /// conceded or has a result stays out, and so does everyone once the game is decided
    /// **[port: the original's saved game keeps a leaver out, since its room never seats one]**.
    pub fn come_back(&mut self, slot: u8) {
        let Some(player) = self.players.get_mut(usize::from(slot)) else { return };
        if !player.present || !player.resigned || player.lost || player.won || self.over {
            return;
        }
        (player.resigned, player.defeated) = (false, false);
        // Playing again, it has its share of the population limit again.
        self.left_before_load &= !(1 << slot);
        if self.teams.formed {
            self.teams.formed = false;
            self.form_teams();
        }
        assert!(!self.out(slot), "in again");
        assert!(slot >= 1, "never the world");
    }

    /// A player's actions that order no unit: a tribute, changes to its selection, and the
    /// orders that send no unit anywhere (`crate::panel_orders`).
    fn apply_player_action(&mut self, player: u8, action: Action) {
        assert!(self.players[usize::from(player)].present, "actions come from players");
        match action {
            Action::Tribute { to, resource, amount } => {
                self.order_tribute(player, to, (resource, amount));
            }
            Action::AddRemoveResources { player: target, resource, amount, add } => {
                self.order_add_remove(target, resource, amount, add);
            }
            Action::Select { unit } => self.order_select(player, unit, true),
            Action::Unselect { unit } => self.order_select(player, unit, false),
            // The patrol orders read their leader before the sort, so they sort in their own run
            // (`World::execute_listed`).
            Action::SortSelection {
                order: crate::selection_orders::ADD_PATROL_POINT | crate::selection_orders::PATROL,
                ..
            } => {}
            Action::SortSelection { order, target } => self.sort_for(player, order, target),
            Action::GroupFormation { message, value } => {
                self.order_group_formation(player, message, value);
            }
            Action::AirportCommand { airport, command, tile, target, append } => {
                self.order_airport_command(player, (airport, command, append), tile, target);
            }
            Action::ClearAirport { airport } => self.order_clear_airport(player, airport),
            Action::IncrementRallyTimer { airport, queue } => {
                self.order_rally_timer(player, airport, queue);
            }
            Action::Scramble { unit, tile } => self.order_scramble(player, unit, tile),
            Action::UnloadPassenger { transport, unit } => {
                self.order_unload_passenger(transport, unit);
            }
            Action::CancelProduction { building } => self.order_cancel_production(player, building),
            Action::Flare { tile } => self.order_flare(player, tile),
            Action::AttackPlayers { defend } => {
                if self.post_attack_players(player, defend) {
                    let _ = self.answer_wonders();
                }
            }
            Action::GameSpeed { speed } => self.order_game_speed(speed),
            // `EEMBuildGate::Execute` (004b3c04) builds over whatever pieces stand there; a
            // line without five refuses here, where the original would read past its list.
            Action::BuildGate { tech, tile, orientation } => {
                let at = (i32::from(tile.0), i32::from(tile.1));
                if let Some(class) = self.gate_class_of(tech) {
                    let _ = self.build_gate(player, class, at, orientation);
                }
            }
            Action::ReportStatistics { clicks, selections } => {
                self.report_interface_statistics(player, clicks, selections);
            }
            // The sender's player, found by its slot (`FUN_0052e6ef`); the clock is not read.
            Action::ClickPoint { x, y } => self.order_click_point(player, (x, y)),
            // For the original's protocol only: the selection's own changes follow it.
            Action::Gesture { .. } => {}
            Action::ShiftMode { on, .. } => self.players[usize::from(player)].shift_mode = on,
            Action::Produce { named, tech, five } => self.order_produce(player, named, tech, five),
            Action::Unproduce { named, tech, five } => {
                self.order_unproduce(player, named, tech, five);
            }
            Action::PlaceBuilding { x, y, tech, shift } => {
                self.order_build_unit(player, (x, y), tech, shift);
            }
            Action::DeleteLeader => {
                if let Some(unit) = self.selection_leader(player) {
                    self.order_delete(player, unit);
                }
            }
            Action::Cheat { code, argument } => self.apply_cheat(code, player, argument),
            Action::IncrementEpoch => self.advance_one_epoch(player),
            Action::GameSaved => self.game_saved(),
            Action::ToggleWorldVisible => self.toggle_world_visible(player),
            Action::CivilizationTimerExpired { warning } => {
                self.civilization_timer_expired(warning);
            }
            Action::CivilizationPurchase { player: buyer, codes, count, first, last } => {
                let count = usize::from(count).min(codes.len());
                self.civilization_purchase(buyer, &codes[..count], (first, last));
            }
            Action::CivilizationRequest { player: asker, codes, count, first, last, premade } => {
                let count = usize::from(count).min(codes.len());
                self.civilization_request(asker, &codes[..count], (first, last), premade);
            }
            _ => self.apply_panel_order(player, action),
        }
        assert!(action.ordered_unit().is_none(), "no unit is ordered");
    }

    /// Player `player` adds unit `id` to its selection, or takes it out (`FUN_0055b2e2`,
    /// `FUN_00554e85`): a bit on the unit. A unit not deleted is selected, a body too; any
    /// unit can be unselected. Another player's unit, or the world's, becomes the one viewed unit instead
    /// (`EEPlayer+0x9d8`), the selection emptied for it, and [`crate::viewed::NONE`] taken out
    /// views nothing.
    /// The player's own unit also joins or leaves its selection's vector
    /// (`crate::selection_order`).
    pub(crate) fn order_select(&mut self, player: u8, id: u32, on: bool) {
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a sender in a slot");
        if on && self.unit(id).is_some_and(|u| u.owner != player) {
            if self.viewable(player, id) {
                self.view_unit(player, id);
            }
            return;
        }
        if !on && (id == crate::viewed::NONE || self.viewed_unit(player) == Some(id)) {
            self.view_nothing(player);
            return;
        }
        if on {
            self.selection_add(player, id);
        } else {
            self.selection_remove(player, id);
        }
        let Some(index) = self.index_of(id) else { return };
        let unit = &mut self.units[crate::map::index(index)];
        if on && unit.deleted {
            return;
        }
        let bit = 1u32 << player;
        unit.selected = if on { unit.selected | bit } else { unit.selected & !bit };
        assert_eq!(unit.selected & bit != 0, on, "selected as asked");
        assert!(unit.selected >> PLAYER_COUNT_MAX == 0, "a bit per slot");
    }

    /// Whether `player`'s selection holds unit `id`.
    pub fn selected_by(&self, player: u8, id: u32) -> bool {
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player slot");
        let selected = self.unit(id).is_some_and(|u| u.selected >> player & 1 == 1);
        assert!(!selected || self.unit(id).is_some(), "only a unit is selected");
        selected
    }

    /// The orders for one unit that end any group pace: explore, attack-ground, patrol, loading
    /// and unloading a transport, stop, a cast on a unit and a heal.
    fn apply_unit_order(&mut self, player: u8, action: Action) {
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a sender in a slot");
        match action {
            Action::Explore { unit } => self.order_explore(player, unit, false),
            Action::AttackGround { unit, tile } => self.order_attack_ground(player, unit, tile),
            Action::Patrol { unit, x, y } => self.order_patrol(player, unit, (x, y)),
            // A named passenger is the original's load on a list of one (`crate::group_load`).
            Action::Load { unit, transport } => self.order_load_list(player, &[unit], transport),
            Action::Unload { transport, x, y } => self.order_unload(player, transport, (x, y)),
            Action::Stop { unit } => self.order_stop(player, unit),
            Action::CastOn { unit, tech, target, tile } => {
                self.order_cast_on(player, unit, tech, (target, tile));
            }
            Action::Heal { unit, target } => self.order_heal(player, unit, target),
            Action::DropOff { unit, building } => self.order_drop_off(player, unit, building),
            _ => unreachable!("only one-unit orders come here"),
        }
        assert!(self.players[usize::from(player)].present, "orders come from players");
    }

    /// Player `player` sets its stance toward `other` (`FUN_0052d5d7`); ignored for itself,
    /// the world's slot, or a slot not in the game. Mutual peace made or ended changes the
    /// teams (`crate::teams`).
    fn order_stance(&mut self, player: u8, other: u8, war: bool) {
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a sender in a slot");
        let usable = other != player && other != 0 && self.player(other).is_some();
        if !usable {
            return;
        }
        self.change_stance(player, other, war);
        // The message's chat line goes to everyone (`EEMSetDiplomaticStance::Execute` 004bddcc).
        let kind = crate::alerts::DiplomacyKind::Stance;
        self.note_diplomacy((player, other), kind, (0, u32::from(war)));
        assert_eq!(self.at_war(player, other), war, "the stance is set");
        assert!(!self.at_war(player, player), "nobody is at war with itself");
    }

    /// Player `player` pays `to` a tribute (`EEMPayTribute::Execute`, 004ba6be): the amount is
    /// counted as sent, added to the receiver's stockpile through `EEPlayer` slot 18 (004a0215,
    /// an `int` add) and counted as received. The message takes nothing from the sender: the
    /// diplomacy form took it as each amount was set, through `EEMAddRemoveResources`
    /// ([`World::order_add_remove`], `notes/players.md` 5). Ignored for a slot not in the game
    /// or a slot that is not a resource, which the original would index unchecked.
    fn order_tribute(&mut self, player: u8, to: u8, (resource, amount): (u8, u32)) {
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a sender in a slot");
        let usable = usize::from(to) < PLAYER_COUNT_MAX
            && self.player(to).is_some()
            && (2..STOCKPILE_SLOTS).contains(&usize::from(resource));
        if !usable || amount == 0 {
            return;
        }
        let slot = usize::from(resource);
        let sender_before = self.players[usize::from(player)].stockpile[slot];
        let receiver = &mut self.players[usize::from(to)].stockpile[slot];
        let before = *receiver;
        let paid = i32::from_ne_bytes(amount.to_ne_bytes());
        *receiver = receiver.wrapping_add(paid);
        self.income_demand(to, slot, paid);
        // Counted as sent and received in the records and rows 17 and 18
        // (`EEPlayer::AddTributeStatistic_004c00d8`), at the message's amount.
        self.add_tribute(player, (crate::player_records::TRIBUTE_SENT, slot), paid);
        self.add_tribute(to, (crate::player_records::TRIBUTE_RECEIVED, slot), paid);
        // The two players hear of it (`EEMPayTribute::Execute`'s chat line).
        let kind = crate::alerts::DiplomacyKind::Tribute;
        self.note_diplomacy((player, to), kind, (resource, amount));
        let after = self.players[usize::from(to)].stockpile[slot];
        assert_eq!(after.wrapping_sub(before), paid, "added");
        assert!(
            to == player || self.players[usize::from(player)].stockpile[slot] == sender_before,
            "the sender pays nothing here"
        );
    }

    /// `EEMAddRemoveResources::Execute` (004b3357, read from the disassembly): player `target`'s
    /// stockpile of `resource` gains `amount` (slot 18, 004a0215) when `add`, or else loses it
    /// (`EEPlayer::SubtractResource` 0055be18) when it is above 0 and no more than the stockpile
    /// compared unsigned (`cmp`, `ja`). The player is the message's own field, not its sender.
    /// Ignored for a slot not in the game or one that is not a resource.
    fn order_add_remove(&mut self, target: u8, resource: u8, amount: u32, add: bool) {
        let usable = usize::from(target) < PLAYER_COUNT_MAX
            && self.player(target).is_some()
            && usize::from(resource) < STOCKPILE_SLOTS;
        if !usable {
            return;
        }
        let held = &mut self.players[usize::from(target)].stockpile[usize::from(resource)];
        let before = *held;
        let change = i32::from_ne_bytes(amount.to_ne_bytes());
        if add {
            *held = held.wrapping_add(change);
        } else if amount > 0 && amount <= u32::from_ne_bytes(held.to_ne_bytes()) {
            *held = held.wrapping_sub(change);
        }
        let after = *held;
        if add {
            self.income_demand(target, usize::from(resource), change);
        }
        assert!(
            after == before || after.wrapping_sub(before).unsigned_abs() == change.unsigned_abs()
        );
        assert!(add || after == before || amount > 0, "a removal of something");
    }

    /// FNV-1a over most of the state, laid out in a fixed order: the value lockstep peers
    /// compare each tick to detect a desync, and replays and benchmarks keep, so that what it
    /// folds in does not change. It leaves out some of what decides later play: the physics
    /// step and the game's clock, the area effects' beat, the waiting commands, the indexes and
    /// more. Two worlds with one checksum may be bound to part; `crate::digest` covers it all
    /// and says where they differ.
    pub fn checksum(&self) -> u64 {
        let mut state = [0u8; STATE_BYTES];
        state[..4].copy_from_slice(&self.tick.to_le_bytes());
        state[4..8].copy_from_slice(&self.random.state().to_le_bytes());
        for (index, player) in self.players.iter().enumerate() {
            let at = 8 + PLAYER_BYTES * index;
            state[at] = u8::from(player.present);
            state[at + 1] = player.flags();
            for (slot, amount) in player.stockpile.iter().enumerate() {
                state[at + 2 + 4 * slot..at + 6 + 4 * slot].copy_from_slice(&amount.to_le_bytes());
            }
            let words = at + 2 + 4 * STOCKPILE_SLOTS;
            for (slot, word) in player.researched.iter().enumerate() {
                state[words + 8 * slot..words + 8 * slot + 8].copy_from_slice(&word.to_le_bytes());
            }
            let enemies = words + 8 * RESEARCHED_WORDS;
            state[enemies..enemies + 4].copy_from_slice(&player.enemies.to_le_bytes());
            state[enemies + 4] = player.epoch;
            state[enemies + 5..enemies + 5 + player.epoch_progress.len()]
                .copy_from_slice(&player.epoch_progress);
        }
        assert_eq!(8 + PLAYER_BYTES * PLAYER_COUNT_MAX, STATE_BYTES, "every byte is state");
        let digest = state.iter().fold(0xcbf2_9ce4_8422_2325u64, |hash, byte| {
            (hash ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3)
        });
        let digest = crate::statistics::hash(&self.players, self.hash_units(self.map.hash(digest)));
        let digest = [self.activations, self.joined, self.contacts.listings]
            .iter()
            .fold(digest, |hash, word| {
                (hash ^ u64::from(*word)).wrapping_mul(0x0000_0100_0000_01b3)
            });
        let digest = self.hash_shots(digest);
        // The ground kept for Farms (save version 300): nothing while none is.
        let digest = self.farm_grounds.all().iter().fold(digest, |hash, kept| {
            let words = crate::farm_ground::FarmGrounds::words(kept);
            words.iter().flat_map(|word| word.to_le_bytes()).fold(hash, |hash, byte| {
                (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3)
            })
        });
        // The airports' queues (save version 305): nothing while they are empty.
        let digest = self.air_queues.all().iter().fold(digest, |hash, place| {
            place.words().iter().flat_map(|word| word.to_le_bytes()).fold(hash, |hash, byte| {
                (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3)
            })
        });
        // What a file's air traffic totals had besides (save version 314): nothing while none.
        let digest = self.air_loaded.words().fold(digest, |hash, word| {
            (hash ^ u64::from(word)).wrapping_mul(0x0000_0100_0000_01b3)
        });
        let digest = self.calamities().iter().fold(digest, |hash, c| {
            let mut hash = hash;
            let words =
                [u32::from(c.class) | u32::from(c.player) << 8 | u32::from(c.cracked) << 16];
            for word in words
                .into_iter()
                .chain([c.caster, c.x.to_bits(), c.y.to_bits()])
                .chain([
                    c.elapsed.to_bits(),
                    c.delay.to_bits(),
                    u32::from_le_bytes(c.pulse.to_le_bytes()),
                ])
                .chain([c.clock.to_bits(), c.spread_clock.to_bits()])
                .chain([c.since_spread.to_bits(), c.storm])
                .chain([c.home.0.to_bits(), c.home.1.to_bits()])
                .chain([u32::from(c.returned) | u32::from(c.ended) << 1])
                .chain(c.afflicted().iter().copied())
            {
                for byte in word.to_le_bytes() {
                    hash = (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3);
                }
            }
            hash
        });
        let digest = self.hash_stats(self.hash_patrols(self.hash_settings(digest)));
        let digest = self.town_lists.hash(self.hash_town_points(digest));
        let digest = self.hash_herds(digest);
        let digest = self.hash_viewed(self.hash_paths(digest));
        let digest = self.hash_older_marks(self.explore_tried.hash(digest));
        let digest = self.hash_tails(digest);
        assert_ne!(digest, 0);
        digest
    }

    /// Folds the shots in flight into `digest`, in launch order: each one's source, its
    /// launcher's height (version 58), target, times, aim point and place on the active list.
    fn hash_shots(&self, digest: u64) -> u64 {
        assert!(self.shot_count <= crate::shots::SHOTS_MAX, "a bounded flight");
        let digest = self.shots[..self.shot_count].iter().fold(digest, |hash, shot| {
            let mut hash = hash;
            for word in [
                shot.id,
                u32::from(shot.projectile),
                shot.source.id,
                u32::from(shot.source.class),
                shot.target,
                shot.due,
                shot.launched,
                shot.source.x.to_bits(),
                shot.source.y.to_bits(),
                shot.source.z.to_bits(),
                shot.point.0.to_bits(),
                shot.point.1.to_bits(),
                shot.activation,
            ] {
                for byte in word.to_le_bytes() {
                    hash = (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3);
                }
            }
            // A ballistic projectile's flight (version 98).
            if let Some(b) = shot.ballistic {
                for word in b.words() {
                    for byte in word.to_le_bytes() {
                        hash = (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3);
                    }
                }
            }
            // A missile's flight (version 88).
            if let Some(m) = shot.missile {
                for word in m.words() {
                    for byte in word.to_le_bytes() {
                        hash = (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3);
                    }
                }
            }
            hash
        });
        assert!(self.shots[..self.shot_count].iter().all(|s| s.source.z.is_finite()), "heights");
        // The ground shots' remains (version 184).
        self.remains().iter().flat_map(crate::remains::Remains::words).fold(digest, |hash, word| {
            word.to_le_bytes().iter().fold(hash, |hash, byte| {
                (hash ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3)
            })
        })
    }

    /// Folds into `digest` the per-player class stats that save version 38 added: flight time,
    /// mana regeneration, healing points, the work period, the area effects and the two
    /// conversion flags, every copy in order; and the graphic (version 81), which decides the
    /// animations the units play (`crate::media`).
    fn hash_stats(&self, digest: u64) -> u64 {
        let digest = self.stats.iter().fold(digest, |hash, stats| {
            let words = [
                stats.flight_milliseconds,
                stats.mana_regeneration,
                stats.healing_points,
                stats.work_rate.to_bits(),
                u32::from(stats.converts_priests) | u32::from(stats.converts_buildings) << 1,
                u32::from_ne_bytes(stats.graphic.to_ne_bytes()),
            ];
            let areas = stats.area_effects.map(|a| u32::from_ne_bytes(a.to_ne_bytes()));
            words
                .iter()
                .chain(&areas)
                .fold(hash, |h, w| (h ^ u64::from(*w)).wrapping_mul(0x0000_0100_0000_01b3))
        });
        assert!(self.stats.len() % PLAYER_COUNT_MAX == 0, "a copy per player and class");
        assert_ne!(digest, 0, "the fold never lands on zero from a nonzero start");
        digest
    }

    /// Folds the per-player settings into `digest`: disabled and obsolete techs, editor-only
    /// techs and population bonuses.
    fn hash_settings(&self, digest: u64) -> u64 {
        let bits = self.disabled.iter().chain(&self.obsolete).chain(&self.opened);
        // The shut techs only where a load left some, so games without any hash as before.
        let shut = self.shut.iter().filter(|words| words.iter().any(|word| *word != 0));
        let words = bits.chain(shut).flatten();
        let digest = words.fold(digest, |hash, word| {
            word.to_le_bytes()
                .iter()
                .fold(hash, |h, b| (h ^ u64::from(*b)).wrapping_mul(0x0000_0100_0000_01b3))
        });
        let digest = self
            .editor_techs
            .iter()
            .fold(digest, |h, e| (h ^ u64::from(*e)).wrapping_mul(0x0000_0100_0000_01b3));
        let bonuses = self.population_bonus.iter().chain(&self.population_tech_bonus);
        let digest = bonuses.fold(digest, |hash, bonus| {
            bonus
                .to_le_bytes()
                .iter()
                .fold(hash, |h, b| (h ^ u64::from(*b)).wrapping_mul(0x0000_0100_0000_01b3))
        });
        let digest =
            (digest ^ u64::from(self.cinematic_end_due)).wrapping_mul(0x0000_0100_0000_01b3);
        let digest = (digest ^ u64::from(self.cinematic)).wrapping_mul(0x0000_0100_0000_01b3);
        let factors = self.conversion_susceptibility.iter().chain(&self.elevation_bonus);
        let digest = factors.fold(digest, |hash, f| {
            f.to_bits()
                .to_le_bytes()
                .iter()
                .fold(hash, |h, b| (h ^ u64::from(*b)).wrapping_mul(0x0000_0100_0000_01b3))
        });
        let digest = self.wonder_powers.iter().fold(digest, |hash, powers| {
            powers
                .bytes()
                .iter()
                .fold(hash, |h, b| (h ^ u64::from(*b)).wrapping_mul(0x0000_0100_0000_01b3))
        });
        let events = self.events.iter().flat_map(|e| e.all().iter().map(|e| e.bytes()));
        let digest = events.fold(digest, |hash, bytes| {
            bytes.iter().fold(hash, |h, b| (h ^ u64::from(*b)).wrapping_mul(0x0000_0100_0000_01b3))
        });
        let ai = self
            .ai_toggles
            .iter()
            .map(|t| u64::from(*t))
            .chain(self.population_target.iter().map(|t| t.map_or(u64::MAX, u64::from)))
            .chain([u64::from(self.sees_all), u64::from(self.sight_off)])
            // The second word was a copy of who is human, which `World::is_human` answers.
            .chain([u64::from(self.handicap_level), 0])
            .chain(
                self.civilization_points
                    .iter()
                    .map(|p| u64::from(u32::from_ne_bytes(p.to_ne_bytes()))),
            )
            .chain(
                self.variables
                    .iter()
                    .flatten()
                    .chain(self.players.iter().flat_map(|p| p.tributes.iter().flatten()))
                    .map(|v| u64::from(u32::from_ne_bytes(v.to_ne_bytes()))),
            )
            .chain([u64::from(self.sun.to_bits()), u64::from(self.day_cycle)])
            .chain(self.chat.bytes().iter().map(|b| u64::from(*b)))
            .chain([u64::try_from(self.chat.bytes().len()).unwrap_or(u64::MAX)]);
        let digest = ai.fold(digest, |h, v| (h ^ v).wrapping_mul(0x0000_0100_0000_01b3));
        let digest = self.hash_computer_players(digest);
        let mut digest = digest;
        self.teams
            .words(&mut |w| digest = (digest ^ u64::from(w)).wrapping_mul(0x0000_0100_0000_01b3));
        let factor = u64::from(self.gather_factor.to_bits());
        let digest = (digest ^ factor).wrapping_mul(0x0000_0100_0000_01b3);
        let variant = self.variant;
        let words = variant.factors().map(|f| u64::from(f.to_bits())).into_iter().chain([
            u64::from(u32::from_ne_bytes(variant.bonus_set.to_ne_bytes())),
            u64::from(u32::from_ne_bytes(variant.building_morale_bonus.to_ne_bytes())),
        ]);
        let pairs = variant.unit_set_factors.iter().zip(variant.unit_sets);
        let words = words.chain(pairs.map(|(f, set)| {
            u64::from(f.to_bits()) << 32 | u64::from(u32::from_ne_bytes(set.to_ne_bytes()))
        }));
        let epochs = self.starting_epochs.iter().chain(&self.highest_epochs);
        let epochs = epochs.chain(&self.wonder_gaps).map(|e| u64::from(*e));
        let digest =
            words.chain(epochs).fold(digest, |h, v| (h ^ v).wrapping_mul(0x0000_0100_0000_01b3));
        assert!(self.editor_techs.len() == PLAYER_COUNT_MAX, "a setting per slot");
        assert!(self.disabled.len() == PLAYER_COUNT_MAX, "a tech set per slot");
        digest
    }

    /// Continues `digest` over what the computer players keep in the world, word by word.
    fn hash_computer_players(&self, digest: u64) -> u64 {
        let files = self.intelligence.iter().flatten().flat_map(|f| f.words());
        // The groups kept alone: a free slot holds nothing.
        let groups = self.groups.live().flat_map(|(player, slot)| self.groups.words(player, slot));
        let packages = self.aid.iter().flat_map(aid::words);
        let research = self.research.iter().flat_map(|r| r.words());
        let walls = self.walls.iter().flat_map(|w| w.words().into_iter().chain(w.further()));
        // The repair sites' ids alone, so a world with none hashes as before.
        let repair_sites =
            self.repair_sites.entries().flat_map(|(owner, id)| [u32::from(owner), id]);
        // The armies on file, so a world whose files list none hashes as before.
        let players = || 0..u8::try_from(PLAYER_COUNT_MAX).expect("few");
        let pairs = players().flat_map(|observer| players().map(move |other| (observer, other)));
        let armies = pairs.flat_map(|at| {
            let count = self.intelligence[usize::from(at.0)][usize::from(at.1)].armies;
            self.standing.of(at, count).iter().flat_map(|a| a.words())
        });
        let hashed = files
            .chain(armies)
            .chain(groups)
            .chain(packages)
            .chain(research)
            .chain(walls)
            .chain(repair_sites)
            .chain(self.build_spill.entries().flat_map(|(unit, site)| [unit, site]))
            .fold(digest, |h, v| (h ^ u64::from(v)).wrapping_mul(0x0000_0100_0000_01b3));
        let mut hashed = hashed;
        for centers in self.centers.iter() {
            centers.visit(&mut |word| {
                hashed = (hashed ^ u64::from(word)).wrapping_mul(0x0000_0100_0000_01b3);
            });
        }
        // The gatherer lists of the computer players that have them alone, so a world no
        // computer player plays hashes as before.
        for lists in self.gatherers.iter().filter(|g| g.built || g.len(0) > 0) {
            lists.visit(&mut |word| {
                hashed = (hashed ^ u64::from(word)).wrapping_mul(0x0000_0100_0000_01b3);
            });
        }
        // What Set AI Variable left, once an effect set anything, so other worlds hash as before.
        if self.ai_variables.any() {
            self.ai_variables.visit(&mut |v: u32| {
                hashed = (hashed ^ u64::from(v)).wrapping_mul(0x0000_0100_0000_01b3);
            });
        }
        if !self.scenario_orders.is_empty() {
            self.scenario_orders.visit(&mut |v: u32| {
                hashed = (hashed ^ u64::from(v)).wrapping_mul(0x0000_0100_0000_01b3);
            });
        }
        // The computer players' wonder notices and flags, once any is set.
        if self.combat.wonders.any() {
            self.combat.wonders.visit(&mut |v: u32| {
                hashed = (hashed ^ u64::from(v)).wrapping_mul(0x0000_0100_0000_01b3);
            });
        }
        // The combat managers' hit buckets, once a citizen's loss was counted.
        if self.combat.hits.any() {
            self.combat.hits.visit(&mut |v: u32| {
                hashed = (hashed ^ u64::from(v)).wrapping_mul(0x0000_0100_0000_01b3);
            });
        }
        // The combat managers' task lists, once a scenario listed a task.
        if !self.tasks.is_empty() {
            for (player, _) in (0u8..).zip(&self.players) {
                self.tasks.visit(player, &mut |v: u32| {
                    hashed = (hashed ^ u64::from(v)).wrapping_mul(0x0000_0100_0000_01b3);
                });
            }
        }
        // The computer players' own state, the hit mailboxes and the lent reductions, once they
        // have stepped: a world no computer player plays hashes as before.
        if self.computer_state.started {
            let mut fold =
                |v: u32| hashed = (hashed ^ u64::from(v)).wrapping_mul(0x0000_0100_0000_01b3);
            self.computer_state.visit(&mut fold);
            self.computer_state.lent_words().into_iter().for_each(&mut fold);
            for pool in self.personnel.iter() {
                pool.words().into_iter().chain(pool.further()).for_each(&mut fold);
            }
        }
        // The favorites a load drew, until the computer players start.
        if self.computer_state.drawn.iter().any(Option::is_some) {
            let words = crate::computer::new_epoch::drawn_words(&self.computer_state.drawn);
            words.into_iter().for_each(|v| {
                hashed = (hashed ^ u64::from(v)).wrapping_mul(0x0000_0100_0000_01b3);
            });
        }
        // The timers `CreateGame`'s computer players were made with, until they start.
        if self.computer_state.constructed.iter().any(Option::is_some) {
            let words = crate::create_game::constructed_words(&self.computer_state.constructed);
            words.into_iter().for_each(|v| {
                hashed = (hashed ^ u64::from(v)).wrapping_mul(0x0000_0100_0000_01b3);
            });
        }
        // An original saved game's computer records, until they start.
        if self.computer_state.loaded.iter().any(Option::is_some) {
            crate::computer::loaded::visit_loaded(&self.computer_state.loaded, &mut |v: u32| {
                hashed = (hashed ^ u64::from(v)).wrapping_mul(0x0000_0100_0000_01b3);
            });
        }
        assert!(self.centers.len() == PLAYER_COUNT_MAX, "a center list per slot");
        assert!(self.walls.len() == PLAYER_COUNT_MAX, "a wall manager per slot");
        hashed
    }

    /// The tick, the generator's state and the path search count, for a save.
    pub(crate) fn save_counters(&self) -> (u32, u32, u32) {
        assert!(self.tick <= TICK_MAX);
        assert!(self.unit_count <= UNIT_COUNT_MAX);
        (self.tick, self.random.state(), self.searches)
    }

    pub(crate) fn load_counters(&mut self, tick: u32, random: u32, searches: u32) {
        self.tick = tick;
        self.random = Random::with_state(random);
        self.searches = searches;
        assert_eq!(self.random.state(), random);
        assert!(tick <= TICK_MAX, "a save holds a tick play reaches");
    }

    /// Starts the clock at `tick` instead of 0, as a game resumed from one of the original's
    /// saved games does (`game::original`). Only an empty world before its first step may be
    /// moved: a unit or a queued command would hold times from the old clock.
    pub fn resume_clock(&mut self, tick: u32) {
        assert_eq!(self.tick, 0, "before the first step");
        assert_eq!(self.unit_count, 0, "before any unit is placed");
        assert!(self.pending.commands().is_empty(), "before any command is queued");
        assert!(tick < TICK_MAX, "a tick play reaches");
        self.tick = tick;
        // At the standard step; a loader that has the original's clock sets it after
        // (`World::resume_game_clock`).
        #[allow(clippy::cast_precision_loss, reason = "a clock, rounded as an f32 is")]
        let milliseconds = tick as f32 * self.step.milliseconds;
        self.clock = crate::time::Clock::at(milliseconds);
        self.area_beat = self.area_beat_of_clock();
        assert_eq!(self.tick(), tick);
    }

    /// Sets the synchronized generator's state, as a saved game's `RTSPhysics::Restore`
    /// (005531fc) puts the stored word back into `+0x18` (`notes/parity.md` 5.4). Only before
    /// the first unit is placed or while a file loads: the multiplayer chunk comes after the
    /// players chunk, so the state is set once the units are (`crate::original`).
    pub fn resume_random(&mut self, state: u32) {
        assert!(self.unit_count == 0 || self.recording.loading, "before play, while loading");
        assert!(self.pending.commands().is_empty(), "before any command is queued");
        self.random = Random::with_state(state);
        self.draws.rewind(state);
        assert_eq!(self.random.state(), state, "the stored word, as it is");
    }

    /// Gives one of player `player`'s units an order now, outside the command stream, as a
    /// resumed saved game's goals do (`game::original`): every peer loads the same file, so
    /// every peer gives the same orders. Applied as a command of the current tick would be.
    pub fn resume_order(&mut self, player: u8, action: Action) {
        assert!(self.player(player).is_some(), "a player in the game");
        assert!(action.ordered_unit().is_some(), "an order for a unit");
        let command = Command { tick: self.tick, player, sequence: 0, action };
        self.apply_order(command);
        assert!(self.tick == command.tick, "the clock does not move");
    }

    /// Hands player `player`'s state to `see`, for a save.
    pub(crate) fn save_player(&self, player: u8, see: &mut dyn FnMut(&Player)) {
        assert!(usize::from(player) < PLAYER_COUNT_MAX);
        let state = &self.players[usize::from(player)];
        assert!(state.present || state.stockpile == [0; STOCKPILE_SLOTS] || player == 0);
        see(state);
    }

    pub(crate) fn load_player(
        &mut self,
        player: u8,
        flags: u8,
        stockpile: [i32; STOCKPILE_SLOTS],
        researched: [u64; RESEARCHED_WORDS],
        enemies: u32,
        (epoch, epoch_progress): (u8, [u8; crate::techs::EPOCH_COUNT as usize]),
    ) {
        let state = &mut self.players[usize::from(player)];
        state.set_flags(flags);
        state.stockpile = stockpile;
        state.researched = researched;
        state.enemies = enemies;
        state.epoch = epoch;
        state.epoch_progress = epoch_progress;
        assert_eq!(self.players[usize::from(player)].epoch, epoch);
        assert_eq!(self.players[usize::from(player)].enemies, enemies);
    }

    /// The queued commands, for a save.
    pub fn pending_commands(&self) -> &[Command] {
        let commands = self.pending.commands();
        assert!(commands.iter().all(|c| c.tick >= self.tick), "past commands are applied");
        assert!(commands.len() <= crate::command::PENDING_COMMANDS_MAX);
        commands
    }

    /// Drops the queued commands: they were for the game a load puts another in the place of.
    pub(crate) fn drop_commands(&mut self) {
        self.pending.clear();
        assert!(self.pending_commands().is_empty(), "none left");
        assert!(self.pending.is_empty(), "none counted");
    }

    pub(crate) fn load_pending(&mut self, command: Command) -> Result<(), Rejected> {
        let queued = self.pending.insert(command, self.tick);
        assert!(queued.is_err() || !self.pending.is_empty());
        assert!(command.tick >= self.tick || queued.is_err(), "the queue refuses the past");
        queued
    }

    /// The projectiles in flight, for drawing.
    pub fn shots(&self) -> &[crate::shots::Shot] {
        assert!(self.shot_count <= crate::shots::SHOTS_MAX, "a bounded sky");
        let shots = &self.shots[..self.shot_count];
        assert!(shots.iter().all(|s| s.due >= self.tick), "none has landed yet");
        shots
    }

    /// Class `class` (a `dbobjects` position), if the rules have it.
    /// The rules' techs, in id order.
    pub fn techs(&self) -> &[crate::techs::Tech] {
        let techs = self.rules.techs;
        assert!(techs.windows(2).all(|w| w[0].id < w[1].id), "sorted by id");
        assert!(techs.len() <= crate::techs::TECH_COUNT_MAX, "a bounded tree");
        techs
    }

    /// Sets the game variant's gather-time factor (finite and not negative; 1 when not).
    pub fn set_gather_factor(&mut self, factor: f32) {
        self.gather_factor = crate::variant::sane_gather(factor);
        assert!(self.gather_factor >= 0.0, "no negative factor");
        assert!(self.gather_factor <= 100.0, "a bounded factor");
        assert!(self.gather_factor.is_finite(), "a finite factor");
    }

    /// A gather period for a resource of `resource_type`: the class's `milliseconds` scaled by
    /// the variant's factor and rounded to nearest, but stone's (type 4), which the code exempts
    /// (disassembly 006118ec).
    pub(crate) fn gather_period(&self, milliseconds: u32, resource_type: i32) -> u32 {
        if resource_type == 4 {
            return milliseconds;
        }
        #[allow(clippy::cast_precision_loss, reason = "a period under 2^24")]
        let scaled = crate::scalar::round_ties_even(milliseconds as f32 * self.gather_factor);
        let period = u32::try_from(scaled.max(0)).expect("not negative");
        assert!(self.gather_factor >= 0.0, "no negative factor");
        assert!(milliseconds == 0 || period > 0 || self.gather_factor < 1.0, "a period");
        period
    }

    /// Whether `player`'s AI toggle `bit` is on (`notes/computer_players.md` 6.2).
    /// Sets toggle `bit` of `player`'s computer player, as a file or a trigger does.
    pub fn set_ai_toggle(&mut self, player: u8, bit: u8, on: bool) {
        assert!(bit.count_ones() == 1, "one toggle");
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player slot");
        let toggles = &mut self.ai_toggles[usize::from(player)];
        *toggles = if on { *toggles | bit } else { *toggles & !bit };
    }

    pub fn ai_toggle(&self, player: u8, bit: u8) -> bool {
        let on = self.ai_toggles.get(usize::from(player)).is_some_and(|t| t & bit != 0);
        assert!(bit.count_ones() == 1, "one toggle");
        assert!(usize::from(player) < PLAYER_COUNT_MAX || !on, "a player slot");
        on
    }

    /// Whether `player` answers yes to the player's slot 29 (`+0x74`, `IsHuman`): only
    /// `EEHumanPlayer`'s (004b129c) does; the base player's and `EEComputerPlayer`'s (004b129f,
    /// both vtables read from the binary) answer no. In the port a player is human when no
    /// computer plays it. The world's own player is one too: `EEWorld` makes it with
    /// `EEHumanPlayer("World", 0)` (005261a3), so its animals path, crowd and look as a
    /// person's units do.
    pub fn is_human(&self, player: u8) -> bool {
        let computer =
            self.computer_state.players.get(usize::from(player)).is_some_and(Option::is_some);
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player slot");
        assert!(player != 0 || !computer, "the world is no computer player");
        !computer
    }

    /// Whether a computer plays `player` (`player+0x9b4`, the `EEComputerPlayer`, which
    /// OwnerIsComputer 5014 reads), as [`World::is_human`] reads the same table.
    pub fn is_computer(&self, player: u8) -> bool {
        let computer =
            self.computer_state.players.get(usize::from(player)).is_some_and(Option::is_some);
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player slot");
        assert!(!computer || !self.is_human(player), "a computer plays no person's slot");
        computer
    }

    /// Whether slot `player` holds a computer player: one that plays, or one a file's load has
    /// read and the first step has yet to start (`computer::loaded`). The original's stands from
    /// `CreateGame_0052599b` on, before its file's units are in, so what a load asks after that,
    /// a waiting path among it (`ReissuePendingPaths_004a3136`), is asked of a computer player.
    /// **[port]** Only the paths' prices ask this. The restore gives units their orders through
    /// play's own code, whose answers it was built on with [`World::is_human`] true until the
    /// first step: asked of a computer there, a loaded citizen came back in another state.
    pub(crate) fn computer_stands(&self, player: u8) -> bool {
        let slot = usize::from(player);
        let state = &self.computer_state;
        assert!(state.players.len() == state.loaded.len(), "a place a slot in both");
        let plays = state.players.get(slot).is_some_and(Option::is_some);
        plays || state.loaded.get(slot).is_some_and(Option::is_some)
    }

    /// Sets computer player `player`'s population target, which then stands for its population
    /// cap (`EEComputerPlayer` slot 31, 004311b9); `None` gives the player's own cap back.
    pub fn set_population_target(&mut self, player: u8, target: Option<u32>) {
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player slot");
        assert!(player != 0 || target.is_none(), "the world has no computer");
        self.population_target[usize::from(player)] = target;
        assert_eq!(self.population_target[usize::from(player)], target, "set");
    }

    /// Sets the combat handicap's level (`notes/combat.md` 1.3), the game's difficulty: 0 easy,
    /// 1 medium, which is none, 2 hard. `EEWorld::SetUpGame` (0052e7c8) copies the game's
    /// options into the world's as it starts (00524b8f), whose difficulty (00524cdd) is the one
    /// `FamilyDamageFactor_004d5f2c` reads; a level of 3 or more goes to 0 (00524ce5).
    pub fn set_handicap_level(&mut self, level: u32) {
        self.handicap_level = u8::try_from(level).ok().filter(|l| *l <= 2).unwrap_or(0);
        assert!(self.handicap_level <= 2, "easy, medium or hard");
        assert!(level > 2 || u32::from(self.handicap_level) == level, "as asked");
    }

    /// The combat handicap's level: the game's difficulty, 0 to 2.
    pub fn handicap_level(&self) -> u8 {
        assert!(self.handicap_level <= 2, "easy, medium or hard");
        self.handicap_level
    }

    /// The handicap on a hit by `attacker`'s unit on `defender`'s (`FamilyDamageFactor_004d5f2c`):
    /// between a human and a computer player, level 0 strengthens the human's hits (× 1.4) and
    /// weakens the computer's (× 0.714), level 2 the reverse; otherwise none. Each player is
    /// asked as the hit lands (its slot `+0x74`, 004d5f77 and 004d5f90), and the world's slot
    /// never counts as human (004d5f7e, 004d5f97).
    pub(crate) fn handicap(&self, attacker: u8, defender: u8) -> crate::combat::Handicap {
        use crate::combat::Handicap;
        let human = |player: u8| player != 0 && self.is_human(player);
        let (by_human, on_human) = (human(attacker), human(defender));
        let handicap = match (self.handicap_level, by_human, on_human) {
            (1, _, _) | (_, true, true) | (_, false, false) => Handicap::None,
            (0, true, false) | (2, false, true) => Handicap::Stronger,
            _ => Handicap::Weaker,
        };
        assert!(handicap == Handicap::None || by_human != on_human, "only across the line");
        assert!(handicap == Handicap::None || self.handicap_level != 1, "level 1 is none");
        handicap
    }

    /// Whether `player` sees the whole map (`EEPlayer+0x465`): every tile counts as explored
    /// and seen to the tests that read the flag.
    pub fn sees_all(&self, player: u8) -> bool {
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player slot");
        let sees = self.sees_all >> player & 1 == 1;
        assert!(self.sees_all >> PLAYER_COUNT_MAX == 0, "a bit per slot");
        sees
    }

    /// Whether `player` has explored tile `(x, y)`, or sees the whole map (`FUN_00404a8a`).
    pub fn explored(&self, player: u8, (x, y): (u32, u32)) -> bool {
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player slot");
        let counted = self.map.visibility(u32::from(player), x, y) != 0;
        let explored = counted || self.sees_all(player);
        assert!(explored || !self.sees_all(player), "whole-map sight explores everything");
        explored
    }

    /// Whether `player`'s sight is on (`RTSPlayer+0x466`): the tests of what a player sees ask it
    /// first (`IsUnitVisibleToPlayer_00631b64`, the sight laid down by units 005ea210).
    pub fn sight_on(&self, player: u8) -> bool {
        self.sight_off >> player & 1 == 0
    }

    /// Sets `player`'s sight on or off as the file's `+0x466` byte says.
    pub(crate) fn set_sight(&mut self, player: u8, on: bool) {
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player slot");
        let bit = 1u32 << player;
        self.sight_off = if on { self.sight_off & !bit } else { self.sight_off | bit };
        assert_eq!(self.sight_on(player), on, "set as asked");
    }

    /// Sets or clears `player`'s whole-map sight (trigger player kinds 9 and 10).
    pub(crate) fn set_sees_all(&mut self, player: u8, sees: bool) {
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player slot");
        let bit = 1u32 << player;
        self.sees_all = if sees { self.sees_all | bit } else { self.sees_all & !bit };
        assert_eq!(self.sees_all(player), sees, "set as asked");
    }

    /// Adds `points` to `player`'s civilization points (player kind 6, `FUN_00521b3f`, which
    /// adds them to both of the civilization's counters), wrapping as the original's `int`.
    pub fn add_civilization_points(&mut self, player: u8, points: u32) {
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player slot");
        let before = self.civilization_points[usize::from(player)];
        let added = before.wrapping_add(i32::from_ne_bytes(points.to_ne_bytes()));
        self.civilization_points[usize::from(player)] = added;
        // The record's earned points and its untouched flag (`+0x38`, `+0x3c`); its points
        // available are the ones above (`crate::civilization_purchase`).
        self.civilizations.add_earned(player, points);
        assert_eq!(added.wrapping_sub(before), i32::from_ne_bytes(points.to_ne_bytes()));
    }

    /// Sets `player`'s civilization points to `points`, both counters, as `CreateGame` (0052599b)
    /// gives every seat but a spectator `dbworld` row 0x4c (`SetPoints` 00521ea7 through
    /// 0055b8cf), which leaves the record's untouched flag set, unlike a trigger's
    /// [`World::add_civilization_points`].
    pub fn set_civilization_points(&mut self, player: u8, points: i32) {
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player slot");
        self.civilization_points[usize::from(player)] = points;
        self.civilizations.set_points(player, points);
        assert_eq!(self.civilization_points(player), points, "as set");
    }

    /// The civilization points triggers have given `player` (player kind 6).
    pub fn civilization_points(&self, player: u8) -> i32 {
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player slot");
        let points = self.civilization_points[usize::from(player)];
        assert!(self.civilization_points.len() == PLAYER_COUNT_MAX, "a count per slot");
        points
    }

    /// `player`'s scenario variable `slot` (0 to 9: attribute ids 11 to 20).
    pub fn variable(&self, player: u8, slot: u32) -> i32 {
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player slot");
        assert!(crate::map::index(slot) < VARIABLE_COUNT, "one of the ten variables");
        self.variables[usize::from(player)][crate::map::index(slot)]
    }

    /// Sets `player`'s scenario variable `slot`, or adds `delta` to it, wrapping as the
    /// original's `int` (`TriggerChangeResource_005ac7f5`, ids 11 to 20).
    pub(crate) fn change_variable(&mut self, player: u8, slot: u32, set: bool, delta: i32) {
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player slot");
        assert!(crate::map::index(slot) < VARIABLE_COUNT, "one of the ten variables");
        let variable = &mut self.variables[usize::from(player)][crate::map::index(slot)];
        let before = *variable;
        *variable = if set { delta } else { before.wrapping_add(delta) };
        assert!(!set || *variable == delta, "set as asked");
        assert!(set || variable.wrapping_sub(before) == delta, "added as asked");
    }

    pub fn class(&self, class: u16) -> Option<&Class> {
        let found = self.rules.classes.get(usize::from(class));
        assert!(found.is_none() || usize::from(class) < self.rules.classes.len(), "in the table");
        assert!(self.rules.classes.len() <= crate::classes::CLASS_COUNT_MAX, "a bounded table");
        found
    }

    pub fn map(&self) -> &Map<'a> {
        &self.map
    }

    pub fn map_mut(&mut self) -> &mut Map<'a> {
        assert!(self.map.side() >= 4);
        assert!(self.map.counters().len() >= crate::map::index(self.map.side() * self.map.side()));
        &mut self.map
    }

    /// Runs the continent manager's map analysis again (`FUN_00426a47`, `crate::continents`):
    /// every tile's land or water area from the tiles' classes as they are now. `World::new`
    /// runs it; a tool or a test that repaints classes afterwards runs it again. The path
    /// storage's cost grid is its scratch, so no search may be suspended.
    pub fn analyze_map(&mut self) {
        assert!(self.paths.queue().is_empty(), "no suspended search holds the grids");
        self.continents.build(&mut self.map, self.path.cost);
        // The sub-sectors are cut from the areas: they are cut again when next needed.
        self.graph.built = false;
        assert!(self.continents.count() > 0, "a map has an area");
    }

    /// The land and water areas (`crate::continents`).
    pub fn continents(&self) -> &crate::continents::Continents {
        assert!(self.continents.count() > 0, "analysed with the world");
        self.continents
    }

    /// The area id of `tile` (`GetTileAreaId_00412f4c`): 0 off the grid or the map.
    pub fn area_at(&self, (x, y): (u32, u32)) -> u16 {
        let area = self.map.area(x, y);
        assert!(area <= self.continents.count(), "a labelled area");
        area
    }
}

#[cfg(test)]
pub(crate) mod tests {

    /// Forms the teams now, as the first step would, and puts back the stances the test set:
    /// forming makes the world's slot and every player enemies (`FUN_0052df23`), and these
    /// tests use slot 0 as an ordinary side whose stances they choose themselves.
    pub(crate) fn form_keeping_stances(world: &mut World<'_>) {
        let mut enemies = [0u32; PLAYER_COUNT_MAX];
        for (player, kept) in (0u8..).zip(enemies.iter_mut()) {
            *kept = world.player_state(player).enemies;
        }
        world.form_teams();
        for (player, kept) in (0u8..).zip(enemies) {
            world.player_state_mut(player).enemies = kept;
        }
        assert!(world.teams.formed, "formed, so the first step forms nothing");
    }
    extern crate std;
    use super::*;
    use crate::combat::Tables;
    use crate::map::{Storage, Tile, counts};
    use crate::units::Order;
    use std::vec;
    use std::vec::Vec;

    /// A fixture's larger unit table ([`crate::units::MoreUnits`]).
    #[derive(Debug)]
    pub(crate) struct Larger(Vec<Unit>);

    impl crate::units::MoreUnits for Larger {
        fn more(&mut self, units: &[Unit]) -> &mut [Unit] {
            self.0[..units.len()].copy_from_slice(units);
            &mut self.0
        }
    }

    /// Everything a test world borrows: a flat 6 by 6 map for two players, room for 64 units,
    /// path storage, one class of fighter at index 1, and even combat tables.
    pub(crate) struct Fixture {
        larger: Option<Larger>,
        /// Players in the world, the world itself included (2 unless a test needs more).
        pub(crate) players: u8,
        tiles: Vec<Tile>,
        heights: Vec<f32>,
        visibility: Vec<u16>,
        units: Vec<Unit>,
        hot: Vec<crate::lookup::Hot>,
        cells: Vec<u32>,
        contacts: Vec<crate::contacts::Node>,
        sub_sectors: Vec<crate::subsectors::SubSector>,
        route_nodes: Vec<crate::routes::Node>,
        world_tables: std::boxed::Box<crate::world_tables::Tables>,
        path_tables: std::boxed::Box<crate::world_tables::PathTables>,
        group_tables: std::boxed::Box<crate::world_tables::GroupTables>,
        tasks: Vec<crate::computer::tasks::Task>,
        /// The room of the marks past a unit's own: a test may leave less.
        pub(crate) marks: Vec<crate::units::OlderMark>,
        /// The room of the tiles explorations tried: a test may leave less.
        pub(crate) tried: Vec<u32>,
        stamp: Vec<u32>,
        cost: Vec<u32>,
        parent: Vec<u32>,
        state: Vec<u8>,
        heap: Vec<(u32, u32, u32)>,
        pub(crate) parked: Vec<path::Parked>,
        pub(crate) classes: Vec<Class>,
        /// Area effect templates by id, for tests that give units effects.
        pub(crate) areas: Vec<crate::effects::Area>,
        pub(crate) calamities: Vec<crate::calamity::Class>,
        pub(crate) upgrades: Vec<crate::upgrades::Upgrade>,
        pub(crate) upgrade_times: Vec<(u32, u32)>,
        /// Each graphic's animations, by position, for tests of tech effect kind 6.
        pub(crate) graphics: Vec<crate::animation::Animations>,
        /// Each graphic effect's type, for tests of a scenario's graphic effects.
        pub(crate) graphic_effects: Vec<i32>,
        /// Unit sets by position, for tests that need them.
        pub(crate) sets: Vec<[u64; crate::effects::SET_WORDS]>,
        stats: Vec<Class>,
        tables: Tables,
        pub(crate) techs: Vec<crate::techs::Tech>,
        pub(crate) effects: Vec<crate::effects::Effect>,
        pub(crate) events: Vec<crate::effects::Event>,
        pub(crate) event_effects: Vec<u16>,
        /// Each of the map's two sides, 6 unless a test sizes it.
        half: u32,
        /// Vertex heights by coordinates, when a test shapes the ground; flat otherwise.
        shape: Option<fn(u32, u32) -> f32>,
    }

    /// Runs `build` on a thread with room for the world's tables, which a debug build passes by
    /// value through several frames.
    fn on_a_large_stack<T: Send + 'static>(
        build: fn() -> std::boxed::Box<T>,
    ) -> std::boxed::Box<T> {
        let thread = std::thread::Builder::new().stack_size(128 << 20).spawn(build);
        thread.unwrap().join().unwrap()
    }

    impl Fixture {
        /// A fixture whose flat map has sides of `half` (so `2 · half` tiles across).
        pub(crate) fn sized(half: u32) -> Fixture {
            let mut fixture = Fixture::new();
            let (tiles, vertices, visibility) = counts(2 * half, 4);
            fixture.half = half;
            fixture.tiles = vec![Tile::default(); tiles as usize];
            fixture.heights = vec![0.0; vertices as usize];
            fixture.visibility = vec![0; visibility as usize];
            for buffer in [&mut fixture.stamp, &mut fixture.cost, &mut fixture.parent] {
                *buffer = vec![0; tiles as usize];
            }
            fixture.state = vec![0; tiles as usize];
            fixture.heap = vec![(0, 0, 0); 4 * tiles as usize];
            fixture.parked = vec![path::Parked::default(); 4 * tiles as usize];
            fixture
        }

        /// Room for 64 units at first and `units` once they are used.
        pub(crate) fn keep_larger(&mut self, units: usize) {
            self.hot = vec![crate::lookup::Hot::default(); units];
            self.contacts = vec![crate::contacts::Node::default(); crate::contacts::nodes(units)];
            self.larger = Some(Larger(vec![Unit::default(); units]));
            assert!(units > self.units.len(), "a larger table");
        }

        /// Room for `units` units, for tests of crowds.
        pub(crate) fn make_room(&mut self, units: u32) {
            assert!(units >= 64, "more than the usual room");
            self.units = vec![Unit::default(); units as usize];
            self.hot = vec![crate::lookup::Hot::default(); units as usize];
            self.contacts =
                vec![crate::contacts::Node::default(); crate::contacts::nodes(units as usize)];
            assert_eq!(self.units.len(), self.hot.len());
        }

        /// Gives every vertex its height from its coordinates, for tests of water and land.
        pub(crate) fn shape(&mut self, height: fn(u32, u32) -> f32) {
            self.shape = Some(height);
            assert!(self.shape.is_some());
        }

        pub(crate) fn new() -> Fixture {
            let (tiles, vertices, visibility) = counts(12, 4);
            let (effects, events, event_effects) = Fixture::catalog();
            Fixture {
                half: 6,
                shape: None,
                players: 2,
                areas: Vec::new(),
                calamities: Vec::new(),
                upgrades: Vec::new(),
                upgrade_times: Vec::new(),
                graphics: Vec::new(),
                graphic_effects: Vec::new(),
                sets: Vec::new(),
                tiles: vec![Tile::default(); tiles as usize],
                heights: vec![0.0; vertices as usize],
                visibility: vec![0; visibility as usize],
                units: vec![Unit::default(); 64],
                larger: None,
                hot: vec![crate::lookup::Hot::default(); 64],
                cells: vec![0; crate::lookup::CHAIN_COUNT],
                sub_sectors: vec![
                    crate::subsectors::SubSector::default();
                    crate::subsectors::SUB_SECTORS_MAX
                ],
                route_nodes: vec![crate::routes::Node::default(); crate::routes::POOL_NODES],
                world_tables: on_a_large_stack(std::boxed::Box::default),
                path_tables: on_a_large_stack(std::boxed::Box::default),
                group_tables: on_a_large_stack(std::boxed::Box::default),
                tasks: vec![
                    crate::computer::tasks::Task::default();
                    crate::computer::tasks::TASKS_MAX
                ],
                marks: vec![crate::units::OlderMark::default(); 1 << 12],
                tried: vec![0; crate::explore_tried::words(1 << 12)],
                contacts: vec![crate::contacts::Node::default(); crate::contacts::nodes(64)],
                stamp: vec![0; 144],
                cost: vec![0; 144],
                parent: vec![0; 144],
                state: vec![0; 144],
                heap: vec![(0, 0, 0); 4096],
                parked: vec![path::Parked::default(); 4096],
                classes: Fixture::classes(),
                stats: vec![Class::default(); PLAYER_COUNT_MAX * 5],
                tables: Tables::even(),
                techs: Fixture::techs(),
                effects,
                events,
                event_effects,
            }
        }

        /// A fighter (1), a citizen (2), a tree (3) and a town center (4).
        fn classes() -> Vec<Class> {
            let fighter = Class {
                present: true,
                hit_points: 50,
                line_of_sight: 3.0,
                range: 1.0,
                reload_milliseconds: 1000,
                maximum_velocity: 2.0,
                attack: 10.0,
                // An armed class with no threat value counts 1, as loading sets it.
                threat_value: 1,
                // A fighting family, as the computer players count (`CountUnit` 0047d7ed).
                family: 2,
                // For the computer players' attacks, as the fighting classes are.
                ai_attack_use: true,
                combat_type: Some(0),
                passes: [true; crate::map::TILE_CLASS_COUNT],
                outer_collision_sphere: 0.25,
                model_scale: 0.5,
                // A land unit (`EEUCLand`): complex, so it sees (`crate::sight`).
                unit_class: 5,
                // Patrol (18) among its buttons, so a patrol order gives it the patrol goal
                // (`class+0x623`, `crate::dispatch_goal`).
                patrol_button: true,
                // With the Set Unit Behavior button (`class+0x621`).
                sets_behavior: true,
                ..Class::default()
            };
            // A citizen who fells a tree in one strike and carries five wood, a tree holding
            // twenty, and a town center that accepts any load.
            let citizen = Class {
                tech_id: 9000,
                work_rate: 1000.0,
                carry_capacity: 5.0,
                gather_milliseconds: [1000, 0, 0, 0, 0, 0, 0],
                // `EEUCCitizen`: no other land class gathers (00616255).
                unit_class: 6,
                // A body to measure room for, so a building lets it out (`crate::exit_spot`).
                inner_collision_sphere: 0.25,
                ..fighter
            };
            let tree = Class {
                present: true,
                hit_points: 1,
                resource_type: 3,
                resource_amount: 20,
                passes: [true; crate::map::TILE_CLASS_COUNT],
                ..Class::default()
            };
            let town_center = Class {
                present: true,
                hit_points: 600,
                // A building (`EEUCBuilding`): complex, so it is active and trains.
                unit_class: 2,
                resource_type: 1,
                tile_size: 3,
                tech_id: 9200,
                // Wide enough that a carrier on any tile round it is within its reach
                // (StorageInRange, `d² ≤ r² × √2`), as the game's 2-tile drop sites of radius 2
                // are.
                inner_collision_sphere: 3.0,
                // A path obstacle, as the game's buildings are, so that builders stand round
                // it, where RepairSiteInRange (0060bc54) wants them, not on it.
                path_obstacle: true,
                // Laid on any ground (the placement test, `crate::placement_test`).
                passes: [true; crate::map::TILE_CLASS_COUNT],
                ..Class::default()
            };
            let classes = vec![Class::default(), fighter, citizen, tree, town_center];
            assert!(classes[1..].iter().all(|c| c.present));
            classes
        }

        /// Gives `class` a tech of its own that a town center trains it by, as every class a
        /// computer player can ask for has: its epoch says which list holds the request.
        pub(crate) fn give_tech(&mut self, class: u16) {
            let id = 9010 + i32::from(class);
            assert!(id < 9060, "below the ids the tests give");
            let at = self.techs.partition_point(|t| t.id < id);
            assert!(self.techs.get(at).is_none_or(|t| t.id != id), "one tech a class");
            let tech = crate::techs::Tech {
                id,
                build_milliseconds: 1000,
                object: i32::from(class),
                producers: [4, 0, 0, 0],
                producer_count: 1,
                ..crate::techs::Tech::default()
            };
            self.techs.insert(at, tech);
            self.classes[usize::from(class)].tech_id = id;
        }

        fn techs() -> Vec<crate::techs::Tech> {
            let techs = vec![
                crate::techs::Tech {
                    id: 9000,
                    costs: [0, 0, 10, 0, 0, 0, 0],
                    build_milliseconds: 1000,
                    object: 2,
                    producers: [4, 0, 0, 0],
                    producer_count: 1,
                    ..crate::techs::Tech::default()
                },
                crate::techs::Tech {
                    // A research at the town center: fighters gain half their attack and
                    // double their hit points (event 0's two effects).
                    id: 9100,
                    build_milliseconds: 500,
                    object: -1,
                    research_event: 0,
                    producers: [4, 0, 0, 0],
                    producer_count: 1,
                    ..crate::techs::Tech::default()
                },
                crate::techs::Tech {
                    // Citizens build town centers for 10 wood in nine seconds: long enough that
                    // hit points come in small steps and sharing the work shows.
                    id: 9200,
                    costs: [0, 0, 0, 10, 0, 0, 0],
                    build_milliseconds: 9000,
                    object: 4,
                    producers: [2, 0, 0, 0],
                    producer_count: 1,
                    ..crate::techs::Tech::default()
                },
            ];
            assert!(techs.windows(2).all(|w| w[0].id < w[1].id), "sorted by id");
            techs
        }

        /// Event 0 runs effects 0 and 1.
        fn catalog() -> (Vec<crate::effects::Effect>, Vec<crate::effects::Event>, Vec<u16>) {
            let effects = vec![
                crate::effects::Effect {
                    kind: 2,
                    attribute: 1,
                    object: 1,
                    multiply: 0.5,
                    ..Default::default()
                },
                crate::effects::Effect {
                    kind: 2,
                    attribute: 6,
                    object: 1,
                    multiply: 1.0,
                    ..Default::default()
                },
            ];
            let events = vec![crate::effects::Event { first: 0, count: 2 }];
            assert_eq!(events[0].count as usize, effects.len());
            (effects, events, vec![0, 1])
        }

        pub(crate) fn world(&mut self, seed: u32) -> World<'_> {
            assert!((2..=4).contains(&self.players), "the fixture holds sight for four");
            // A copy of every class per player slot, however many classes a test gave.
            self.stats.resize(PLAYER_COUNT_MAX * self.classes.len(), Class::default());
            let half = self.half;
            let (_, _, seen) = counts(2 * half, u32::from(self.players));
            let storage = Storage {
                tiles: &mut self.tiles,
                heights: &mut self.heights,
                visibility: &mut self.visibility[..seen as usize],
            };
            let players = u32::from(self.players);
            let map = match self.shape {
                Some(shape) => {
                    let mut height = |x, y| shape(x, y);
                    Map::generated(half, half, players, &mut height, &mut |_, _| (0, 0), storage)
                }
                None => Map::flat(half, half, players, 0, storage),
            }
            .unwrap();
            let path = path::Storage {
                stamp: &mut self.stamp,
                cost: &mut self.cost,
                parent: &mut self.parent,
                state: &mut self.state,
                heap: &mut self.heap,
                parked: &mut self.parked,
            };
            let catalog = crate::effects::Catalog {
                effects: &self.effects,
                events: &self.events,
                event_effects: &self.event_effects,
                sets: &self.sets,
                listless: &[],
                areas: &self.areas,
                calamities: &self.calamities,
                upgrades: &self.upgrades,
                upgrade_times: &self.upgrade_times,
                graphics: &self.graphics,
                graphic_effects: &self.graphic_effects,
            };
            let rules =
                Rules { classes: &self.classes, combat: &self.tables, techs: &self.techs, catalog };
            let storage = crate::units::Storage {
                units: &mut self.units,
                more: self
                    .larger
                    .as_mut()
                    .map(|more| more as &mut (dyn crate::units::MoreUnits + 'static)),
                hot: &mut self.hot,
                cells: &mut self.cells,
                contacts: &mut self.contacts,
                sub_sectors: &mut self.sub_sectors,
                route_nodes: &mut self.route_nodes,
                tables: &mut self.world_tables,
                path_tables: &mut self.path_tables,
                group_tables: &mut self.group_tables,
                tasks: &mut self.tasks,
                marks: &mut self.marks,
                tried: &mut self.tried,
            };
            World::new(seed, self.players, map, rules, storage, &mut self.stats, path)
        }
    }

    /// The synchronized generator starts at the seed as it is (0 stays 0, as the start message
    /// stores it), and every tick, even one with nothing on the map, draws twice from it: the
    /// tick's draw and the wind's. Its state enters both checksums.
    /// A player who left the game (`resign`, a LAN game's dropped or resigned person) stays in
    /// the world with its queues and foundations, and a cancel or a deleted foundation still
    /// refunds it (`RefundCost` 005546f5): `present` is set when the game starts and never
    /// cleared, so the refund's check holds for a leaver.
    #[test]
    fn a_player_who_left_is_still_refunded() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(0);
        world.resign(1);
        assert!(world.out(1), "gone");
        let before = world.players[1].stockpile;
        let mut price = [0i32; STOCKPILE_SLOTS];
        price[2] = 40;
        price[3] = 7;
        world.give_back(1, &price);
        assert_eq!(world.players[1].stockpile[2], before[2] + 40, "food back");
        assert_eq!(world.players[1].stockpile[3], before[3] + 7, "wood back");
    }

    /// The synchronized generator starts at the seed as it is (0 stays 0, as the start message
    /// stores it), and every tick, even one with nothing on the map, draws twice from it: the
    /// tick's draw and the wind's. Its state enters both checksums.
    #[test]
    fn every_tick_draws_twice() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(0);
        assert_eq!(world.random_state(), 0, "the seed is the state");
        let mut expected = Random::with_state(0);
        let before =
            (world.checksum(), world.original_checksum(crate::parity::OriginalCounters::default()));
        for _ in 0..3 {
            world.step();
            expected.next_in_series();
            expected.next_in_series();
            assert_eq!(world.random_state(), expected.state(), "two draws a tick");
        }
        assert_ne!(world.checksum(), before.0, "the port's checksum covers the state");
        let after = world.original_checksum(crate::parity::OriginalCounters::default());
        assert_eq!(after.wrapping_sub(before.1), expected.state().wrapping_add(3), "and its sum");
    }

    /// A town center trains twenty Citizens (object 32) with the Female Citizen (480) available:
    /// some come out female, some not, every one of the two kinds.
    #[test]
    fn some_citizens_come_out_female() {
        use crate::units::{CITIZEN, FEMALE_CITIZEN};
        let mut fixture = Fixture::new();
        let mut citizen = fixture.classes[2];
        fixture.classes.resize(usize::from(FEMALE_CITIZEN) + 1, Class::default());
        citizen.tech_id = 9700;
        fixture.classes[usize::from(CITIZEN)] = citizen;
        citizen.tech_id = 9800;
        fixture.classes[usize::from(FEMALE_CITIZEN)] = citizen;
        for (id, object) in [(9700, CITIZEN), (9800, FEMALE_CITIZEN)] {
            fixture.techs.push(crate::techs::Tech {
                id,
                build_milliseconds: 100,
                object: i32::from(object),
                producers: [4, 0, 0, 0],
                producer_count: 1,
                ..crate::techs::Tech::default()
            });
        }
        let mut world = fixture.world(5);
        let hall = world.spawn(1, 4, 5.5, 5.5, None).unwrap();
        for tick in 0..20 {
            let action = Action::Train { building: hall, class: CITIZEN };
            world.submit(Command { tick: tick * 10, player: 1, sequence: tick, action }).unwrap();
        }
        for _ in 0..2000 {
            world.step();
        }
        let count = |class| world.units().iter().filter(|u| u.class == class).count();
        assert!(count(CITIZEN) > 0 && count(FEMALE_CITIZEN) > 0, "both kinds come out");
        assert_eq!(count(CITIZEN) + count(FEMALE_CITIZEN), 20, "every one a citizen");
    }

    /// A town center with a rally point trains a citizen, which walks to the rally tile;
    /// another player cannot set the rally; a click on the building itself clears it, and one
    /// on a unit gone from the world changes nothing.
    #[test]
    fn trained_units_go_to_the_rally_point() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(5);
        world.set_stockpile(1, [0, 0, 30, 0, 0, 0, 0]);
        let hall = world.spawn(1, 4, 5.5, 5.5, None).unwrap();
        world.selection_add(1, hall);
        let order = |tick, player, sequence, action| Command { tick, player, sequence, action };
        let rally = |tile, target| Action::SetRally { building: hall, tile, target };
        world.submit(order(0, 0, 0, rally((2, 2), crate::command::NO_TARGET))).unwrap();
        world.submit(order(0, 1, 0, rally((8, 6), crate::command::NO_TARGET))).unwrap();
        world.submit(order(0, 1, 1, Action::Train { building: hall, class: 2 })).unwrap();
        world.step();
        let place = |world: &World<'_>| world.unit(hall).unwrap().rally.first().map(|r| r.place());
        assert_eq!(place(&world), Some(Some((8, 6))), "the owner's rally only");
        for _ in 0..300 {
            world.step();
        }
        let citizen = world.units().iter().find(|u| u.class == 2).copied().unwrap();
        assert_eq!(citizen.tile(), (8, 6), "the new citizen went to the rally point");
        world.submit(order(301, 1, 2, rally((5, 5), 9999))).unwrap();
        world.step();
        assert_eq!(place(&world), Some(Some((8, 6))), "a unit gone changes nothing");
        world.submit(order(302, 1, 3, rally((5, 5), hall))).unwrap();
        world.step();
        assert_eq!(place(&world), None, "the building itself clears it");
    }

    /// Set Rally Point on a town center (object 0x23) also sets it on the selected capitol
    /// (0x29, equivalent by `IsEquivalentObjectId_00620f6b`) and the selected second town
    /// center, but not on an unselected town center nor on a selected building of another
    /// family (object 0x24). Two runs agree.
    #[test]
    fn a_rally_point_is_shared_by_equivalent_selected_buildings() {
        let run = || {
            let mut fixture = Fixture::new();
            fixture.classes.resize(0x2a, Class::default());
            for object in [0x23, 0x24, 0x29] {
                fixture.classes[object] = fixture.classes[4];
            }
            let mut world = fixture.world(5);
            let at =
                |world: &mut World<'_>, class, (x, y)| world.spawn(1, class, x, y, None).unwrap();
            let first = at(&mut world, 0x23, (1.5, 6.5));
            let second = at(&mut world, 0x23, (4.5, 6.5));
            let (capitol, other) =
                (at(&mut world, 0x29, (7.5, 6.5)), at(&mut world, 0x24, (10.5, 6.5)));
            let alone = at(&mut world, 0x23, (4.5, 9.5));
            for (sequence, unit) in (0u32..).zip([first, second, capitol, other]) {
                let action = Action::Select { unit };
                world.submit(Command { tick: 0, player: 1, sequence, action }).unwrap();
            }
            let target = crate::command::NO_TARGET;
            let action = Action::SetRally { building: first, tile: (3, 3), target };
            world.submit(Command { tick: 0, player: 1, sequence: 9, action }).unwrap();
            world.step();
            let rally = |id| world.unit(id).unwrap().rally.first().and_then(|r| r.place());
            assert_eq!([rally(first), rally(second), rally(capitol)], [Some((3, 3)); 3]);
            assert_eq!((rally(other), rally(alone)), (None, None), "other family, unselected");
            world.checksum()
        };
        assert_eq!(run(), run(), "deterministic");
        assert!(crate::classes::equivalent_objects(0x24, 0x41), "the second family");
        assert!(!crate::classes::equivalent_objects(0x42, 0x42), "an airport has none");
    }

    /// With a population limit of 2 and one player besides nature, that player's cap is 2, and
    /// slot 30 lets its units take one more (`crate::can_build`): with two citizens, two orders
    /// are both queued and paid (the command asks no population, `FUN_005e8908`); the first
    /// starts and comes out as the third. The second starts in that same update, whose test
    /// reads the added units alone (`+0xb10`, which the third raises as it joins its
    /// player at the tick's end, `EEPlayer::AddUnit` 005549d1: 2 + 1 is within 1 + 2), runs its time, and then waits finished, asking
    /// every five seconds (00624f1b: 3 + 1 is over 1 + 2), until the limit is 3.
    #[test]
    fn the_population_cap_holds() {
        let mut fixture = Fixture::new();
        fixture.classes[2].population = 1;
        let mut world = fixture.world(5);
        world.set_stockpile(1, [0, 0, 30, 0, 0, 0, 0]);
        world.set_population_limit(2);
        let hall = world.spawn(1, 4, 5.5, 5.5, None).unwrap();
        world.spawn(1, 2, 3.5, 6.5, None).unwrap();
        world.spawn(1, 2, 3.5, 5.5, None).unwrap();
        assert_eq!((world.population_used(1), world.population_cap(1)), (2, Some(2)));
        let train = |tick| Command {
            tick,
            player: 1,
            sequence: tick,
            action: Action::Train { building: hall, class: 2 },
        };
        world.submit(train(0)).unwrap();
        world.submit(train(1)).unwrap();
        world.step();
        world.step();
        assert_eq!(world.unit(hall).unwrap().queue_length, 2, "both queued");
        assert_eq!(world.player(1).unwrap().stockpile[2], 10, "both paid");
        for _ in 0..60 {
            world.step();
        }
        assert_eq!(world.population_used(1), 3, "the third citizen came out, one over the cap");
        let waiting = world.unit(hall).unwrap();
        assert_eq!(waiting.queue_length, 1, "the second waits");
        assert!((1..=5000).contains(&waiting.production_milliseconds), "finished, to ask again");
        for _ in 0..200 {
            world.step();
        }
        assert_eq!(world.population_used(1), 3, "still no room");
        world.set_population_limit(3);
        for _ in 0..=100 {
            world.step();
        }
        assert_eq!(world.population_used(1), 4, "let out under 3");
        assert_eq!(world.unit(hall).unwrap().queue_length, 0, "none left");
    }

    /// The population limit is shared among the players in use past the world's slot
    /// (`RTSWorld::virtual_1` 0053b728 to `+0xcc`), not every slot the file has: a limit of 30
    /// over three players gives each 10, and with two in use (the world and one player) the
    /// one player takes all 30.
    #[test]
    fn the_population_share_counts_the_players_in_use() {
        let mut fixture = Fixture::new();
        fixture.players = 4;
        let mut world = fixture.world(5);
        world.set_population_limit(30);
        assert_eq!(world.population_cap(1), Some(10), "three players share");
        world.set_players_in_use(2);
        assert_eq!(world.population_cap(1), Some(30), "one player in use takes it all");
    }

    /// A citizen lays a town center foundation for 10 wood; deleting it gives back 85% (8);
    /// deleting the citizen gives nothing; another player's delete is ignored.
    #[test]
    fn deleting_a_foundation_refunds_part() {
        crate::behavior::citizens::tests::with_fixture(|_| {}, deleting_a_foundation);
    }

    /// [`deleting_a_foundation_refunds_part`] on a world whose citizens run the script.
    fn deleting_a_foundation(world: &mut World<'_>) {
        world.set_stockpile(1, [0, 0, 0, 10, 0, 0, 0]);
        let citizen = world.spawn(1, 2, 4.5, 4.5, None).unwrap();
        let order = |tick, player, action| Command { tick, player, sequence: tick, action };
        world.submit(order(0, 1, Action::Build { unit: citizen, class: 4, tile: (5, 5) })).unwrap();
        world.step();
        let site = world.units().iter().find(|u| u.class == 4).copied().unwrap();
        assert!(site.foundation && world.player(1).unwrap().stockpile[3] == 0, "laid and paid");
        world.submit(order(1, 0, Action::Delete { unit: site.id })).unwrap();
        world.step();
        assert!(world.unit(site.id).unwrap().alive, "not another player's to delete");
        world.submit(order(2, 1, Action::Delete { unit: site.id })).unwrap();
        world.step();
        assert!(!world.unit(site.id).unwrap().alive, "deleted");
        assert_eq!(world.player(1).unwrap().stockpile[3], 8, "85% of 10 back");
        world.submit(order(3, 1, Action::Delete { unit: citizen })).unwrap();
        world.step();
        assert!(!world.unit(citizen).unwrap().alive, "a unit deleted");
        assert_eq!(world.player(1).unwrap().stockpile[3], 8, "and nothing back for it");
    }

    /// The town centres (`notes/players.md` 9.6): with the fixture's town center (4) a producer
    /// of the Citizen tech, player 1 with none may lay one and has the Capitol open and the
    /// Settlement closed; once its foundation stands it is counted, the toggles swap, a second
    /// town center order is refused, and the last finished one cannot be deleted though a
    /// spare can. Two runs agree.
    #[test]
    fn town_centres_close_the_capitol_and_guard_the_last() {
        let mut checksums = Vec::new();
        for _ in 0..2 {
            let prepare = |fixture: &mut Fixture| town_techs(fixture);
            crate::behavior::citizens::tests::with_fixture(prepare, |world| {
                checksums.push(town_centres(world));
            });
        }
        assert_eq!(checksums[0], checksums[1], "deterministic");
    }

    /// The Settlement's, the Capitol's and the Citizen's techs: the citizen (2) builds the first
    /// two, the town center (4) trains the citizen.
    fn town_techs(fixture: &mut Fixture) {
        for (id, object) in [(SETTLEMENT_TECH, 3), (CAPITOL_TECH, 4), (CITIZEN_TECH, 2)] {
            let at = fixture.techs.partition_point(|t| t.id < id);
            let producers = [if id == CITIZEN_TECH { 4 } else { 2 }, 0, 0, 0];
            let tech = crate::techs::Tech {
                id,
                object,
                producers,
                producer_count: 1,
                ..crate::techs::Tech::default()
            };
            fixture.techs.insert(at, tech);
        }
    }

    /// [`town_centres_close_the_capitol_and_guard_the_last`] on a world whose citizens run the
    /// script; returns its checksum at the end.
    fn town_centres(world: &mut World<'_>) -> u64 {
        world.set_stockpile(1, [0, 0, 0, 30, 0, 0, 0]);
        let citizen = world.spawn(1, 2, 4.5, 4.5, None).unwrap();
        assert_eq!(world.citizen_producers(1), 0);
        assert!(world.town_tech_open(1, CAPITOL_TECH) && !world.town_tech_open(1, SETTLEMENT_TECH));
        let build = |tick, tile| Command {
            tick,
            player: 1,
            sequence: tick,
            action: Action::Build { unit: citizen, class: 4, tile },
        };
        world.submit(build(0, (5, 5))).unwrap();
        world.step();
        assert_eq!(world.citizen_producers(1), 1, "a foundation counts");
        assert!(!world.town_tech_open(1, CAPITOL_TECH) && world.town_tech_open(1, SETTLEMENT_TECH));
        world.submit(build(1, (2, 6))).unwrap();
        world.step();
        assert_eq!(world.units().iter().filter(|u| u.class == 4).count(), 1, "refused");
        let first = world.units().iter().find(|u| u.class == 4).unwrap().id;
        let index = world.index_of(first).unwrap();
        world.unit_mut(index).foundation = false;
        let spare = world.spawn(1, 4, 6.5, 8.5, None).unwrap();
        let delete = |tick, unit| Command {
            tick,
            player: 1,
            sequence: tick,
            action: Action::Delete { unit },
        };
        world.submit(delete(2, spare)).unwrap();
        world.step();
        assert!(!world.unit(spare).unwrap().alive, "a spare is deleted");
        world.submit(delete(3, first)).unwrap();
        world.step();
        assert!(world.unit(first).unwrap().alive, "the last finished one stays");
        world.checksum()
    }

    /// A town center queues two citizens for 10 food each; dropping one takes the queued copy
    /// behind the one in production and refunds it; dropping again cancels the one in
    /// production, refunding it too, so the stockpile is back where it began.
    #[test]
    fn queued_items_are_dropped_and_refunded() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(5);
        world.set_stockpile(1, [0, 0, 30, 0, 0, 0, 0]);
        let hall = world.spawn(1, 4, 5.5, 5.5, None).unwrap();
        let order = |tick, action| Command { tick, player: 1, sequence: tick, action };
        world.submit(order(0, Action::Train { building: hall, class: 2 })).unwrap();
        world.submit(order(1, Action::Train { building: hall, class: 2 })).unwrap();
        world.step();
        world.step();
        world.step();
        assert_eq!(world.player(1).unwrap().stockpile[2], 10, "two paid for");
        assert_eq!(world.unit(hall).unwrap().queue_length, 2);
        world.submit(order(3, Action::Dequeue { building: hall, tech: 9000 })).unwrap();
        world.step();
        assert_eq!(world.player(1).unwrap().stockpile[2], 20, "the queued one refunded");
        assert_eq!(world.unit(hall).unwrap().queue_length, 1, "one left, in production");
        world.submit(order(4, Action::Dequeue { building: hall, tech: 9000 })).unwrap();
        world.step();
        assert_eq!(world.player(1).unwrap().stockpile[2], 30, "the one in production refunded");
        assert_eq!(world.unit(hall).unwrap().queue_length, 0);
        world.submit(order(5, Action::Dequeue { building: hall, tech: 9000 })).unwrap();
        world.step();
        assert_eq!(world.player(1).unwrap().stockpile[2], 30, "nothing more to drop");
    }

    /// A building raised across a walker's planned path stops it entering the building's
    /// tiles (`notes/movement.md` 3.1): it slides or gives up waypoints, but never stands on
    /// them, and it counts the time it spent blocked.
    #[test]
    fn a_new_building_blocks_a_planned_path() {
        let mut fixture = Fixture::new();
        fixture.classes[4].blocks = true;
        // Collisions on, so the walker keeps its blocked time past its collision step
        // (`ResolveCollisions` 00549e61 clears it for a unit with them off).
        fixture.classes[1].path_obstacle = true;
        let mut world = fixture.world(5);
        let walker = world.spawn(1, 1, 2.5, 6.5, None).unwrap();
        let order = |tick, player, action| Command { tick, player, sequence: tick, action };
        world.submit(order(0, 1, Action::Move { unit: walker, goal: (10, 6) })).unwrap();
        world.step();
        world.step();
        assert!(world.unit(walker).unwrap().waypoints_left() > 0, "a path planned");
        world.spawn(1, 4, 6.5, 6.5, None).unwrap();
        let mut blocked = false;
        for _ in 0..600 {
            world.step();
            let unit = *world.unit(walker).unwrap();
            let (x, y) = unit.tile();
            assert!(
                !((5..=7).contains(&x) && (5..=7).contains(&y)),
                "inside the building at ({x}, {y})"
            );
            blocked |= unit.blocked_ms > 0.0 || unit.waypoints_left() == 0;
        }
        assert!(blocked, "the building was met");
    }

    /// The game variant's gather factor scales every gather period but stone's, rounded to
    /// nearest: Standard's 1.66 makes a 1000 ms wood period 1660 ms and leaves stone at 1000.
    #[test]
    fn the_variant_slows_gathering_but_stone() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(5);
        assert_eq!(world.gather_period(1000, 3), 1000, "1 by default");
        world.set_gather_factor(1.66);
        assert_eq!(world.gather_period(1000, 3), 1660, "wood scaled");
        assert_eq!(world.gather_period(1000, 4), 1000, "stone exempt");
        world.set_gather_factor(f32::NAN);
        assert_eq!(world.gather_period(1000, 3), 1000, "a bad factor is 1");
    }

    /// A unit walking to a tile stops on a Stop command: no order, no path, no goal; another
    /// player's Stop for it does nothing.
    #[test]
    fn units_stop() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(5);
        let walker = world.spawn(1, 1, 3.5, 6.5, None).unwrap();
        let order = |tick, player, action| Command { tick, player, sequence: tick, action };
        world.submit(order(0, 1, Action::Move { unit: walker, goal: (9, 6) })).unwrap();
        world.step();
        world.step();
        assert!(world.unit(walker).unwrap().order != Order::Idle, "walking");
        world.submit(order(2, 0, Action::Stop { unit: walker })).unwrap();
        world.step();
        assert!(world.unit(walker).unwrap().order != Order::Idle, "another's stop is ignored");
        world.submit(order(3, 1, Action::Stop { unit: walker })).unwrap();
        world.step();
        let stopped = *world.unit(walker).unwrap();
        assert_eq!(stopped.order, Order::Idle, "stopped");
        assert_eq!(stopped.waypoint_count, 0, "no path");
        assert!(stopped.goal == crate::behavior::Goal::default(), "no goal");
    }

    /// As the original's diplomacy form pays a tribute: each amount set takes it from the
    /// sender (`EEMAddRemoveResources`, refused past what it holds, compared unsigned), and the
    /// tribute only gives it to the receiver (`EEMPayTribute`); clearing gives it back. A slot
    /// that is not a resource, or a player not in the game, changes nothing.
    #[test]
    fn tributes_are_paid_as_the_form_sets_them() {
        let mut fixture = Fixture::new();
        fixture.players = 3;
        let mut world = fixture.world(5);
        world.set_stockpile(1, [0, 0, 100, 0, 0, 40, 0]);
        world.set_stockpile(2, [0; STOCKPILE_SLOTS]);
        let command = |sequence, action| Command { tick: 0, player: 1, sequence, action };
        let change = |player, resource, amount, add| Action::AddRemoveResources {
            player,
            resource,
            amount,
            add,
        };
        for (sequence, action) in (0..).zip([
            change(1, 2, 30, false),
            change(1, 5, 500, false),
            Action::Tribute { to: 2, resource: 2, amount: 30 },
            change(1, 5, 10, false),
            change(1, 5, 10, true),
            change(1, 9, 10, true),
            change(7, 2, 10, true),
            Action::Tribute { to: 2, resource: 9, amount: 10 },
        ]) {
            world.submit(command(sequence, action)).unwrap();
        }
        world.step();
        assert_eq!(world.player(1).unwrap().stockpile, [0, 0, 70, 0, 0, 40, 0], "paid as set");
        assert_eq!(world.player(2).unwrap().stockpile, [0, 0, 30, 0, 0, 0, 0], "received");
        // The tribute records (`AddTributeStatistic_004c00d8`): food (slot 2) sent by 1 and
        // received by 2, attributes 21 and 22; no gold (attributes 27 and 28) went.
        assert_eq!((world.tribute(1, 21), world.tribute(2, 22)), (Some(30), Some(30)));
        assert_eq!((world.tribute(1, 27), world.tribute(2, 28)), (Some(0), Some(0)));
        assert_eq!(world.tribute(2, 21), Some(0), "nothing sent by the receiver");
        // Only the tribute that went through tells the view (the one of slot 9 was ignored).
        let (lines, count) = world.alerts().diplomacy_lines_since(0);
        let lines: Vec<_> = lines.copied().collect();
        assert_eq!(count, 1, "one line");
        assert_eq!((lines[0].from, lines[0].to, lines[0].resource), (1, 2, 2));
        assert_eq!(lines[0].amount, 30);
    }

    /// A stance change tells the view once, with the war flag, and a tribute to oneself or a
    /// stance toward an absent player tells nothing.
    #[test]
    fn a_stance_change_tells_the_view() {
        let mut fixture = Fixture::new();
        fixture.players = 3;
        let mut world = fixture.world(5);
        let command = |sequence, action| Command { tick: 0, player: 1, sequence, action };
        world.submit(command(0, Action::SetStance { other: 2, war: true })).unwrap();
        world.submit(command(1, Action::SetStance { other: 9, war: true })).unwrap();
        world.step();
        let (lines, count) = world.alerts().diplomacy_lines_since(0);
        let lines: Vec<_> = lines.copied().collect();
        assert_eq!(count, 1, "the absent player's is ignored");
        assert_eq!((lines[0].from, lines[0].to), (1, 2));
        assert_eq!(lines[0].kind, crate::alerts::DiplomacyKind::Stance);
        assert_eq!(lines[0].amount, 1, "war");
    }

    /// A report of a peer's clicks and selections (`EEMReportStatistics`, 0xa6) sets that
    /// peer's statistics 20 and 21, on its tick, as every peer runs it.
    #[test]
    fn reports_set_the_clicks_and_selections() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(5);
        let action = Action::ReportStatistics { clicks: 12, selections: 3 };
        world.submit(Command { tick: 0, player: 1, sequence: 0, action }).unwrap();
        world.step();
        let statistics = world.player(1).unwrap().statistics;
        assert_eq!((statistics.last(20), statistics.last(21)), (12, 3));
        assert_eq!(world.player(0).unwrap().statistics.last(20), 0, "the sender's alone");
    }

    /// An order of a player who has left finds no player (`FindPlayerByNumber_0052e6ef`): the
    /// report sent before the leaving counts, the one behind it in the same tick and the one a
    /// tick later do not.
    #[test]
    fn a_leavers_later_orders_do_nothing() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(5);
        let report = |clicks| Action::ReportStatistics { clicks, selections: 1 };
        let orders =
            [(0, 0, report(3)), (0, 1, Action::Resign), (0, 2, report(7)), (1, 3, report(9))];
        for (tick, sequence, action) in orders {
            world.submit(Command { tick, player: 1, sequence, action }).unwrap();
        }
        world.step();
        assert!(world.player(1).unwrap().resigned, "left");
        world.step();
        assert_eq!(world.player(1).unwrap().statistics.last(20), 3, "only what came before");
    }

    /// Two peers receive the same commands in different orders; they apply them identically,
    /// so their checksums agree every tick, and the commands take effect on their tick.
    #[test]
    fn peers_agree_whatever_order_commands_arrive_in() {
        let commands = [
            Command { tick: 3, player: 1, sequence: 0, action: Action::Resign },
            Command { tick: 3, player: 0, sequence: 4, action: Action::Resign },
        ];
        let (mut first, mut second) = (Fixture::new(), Fixture::new());
        let (mut a, mut b) = (first.world(42), second.world(42));
        a.submit(commands[0]).unwrap();
        a.submit(commands[1]).unwrap();
        b.submit(commands[1]).unwrap();
        b.submit(commands[0]).unwrap();
        for _ in 0..6 {
            crate::digest::assert_alike(&a, &b);
            assert_eq!(a.player(1).unwrap().resigned, a.tick() > 3);
            a.step();
            b.step();
        }
        assert_eq!(
            a.submit(Command { tick: 9, player: 5, sequence: 0, action: Action::Resign }),
            Err(Rejected::NoSuchPlayer)
        );
        // Each seed's world is built in a frame of its own, so this one holds two worlds.
        #[inline(never)]
        fn seeded(seed: u32) -> u64 {
            Fixture::new().world(seed).checksum()
        }
        assert_ne!(seeded(1), seeded(2));
    }

    /// A stance command clears and sets war toward another player on its tick, and the
    /// checksum sees it; toward itself, the world's slot or an absent slot it is ignored.
    #[test]
    fn players_set_their_stances() {
        let mut fixture = Fixture::new();
        fixture.players = 3;
        let mut world = fixture.world(7);
        let stance = |tick, sequence, other, war| Command {
            tick,
            player: 1,
            sequence,
            action: Action::SetStance { other, war },
        };
        assert!(world.at_war(1, 2) && world.at_war(2, 1), "the fixture starts at war");
        form_keeping_stances(&mut world);
        world.submit(stance(1, 0, 2, false)).unwrap();
        world.submit(stance(1, 1, 1, true)).unwrap();
        world.submit(stance(1, 2, 0, true)).unwrap();
        let before = world.checksum();
        world.step();
        assert!(world.at_war(1, 2), "not before its tick");
        world.step();
        assert!(!world.at_war(1, 2), "peace is made");
        assert!(world.at_war(2, 1), "on one side only");
        assert!(!world.at_war(1, 1) && !world.at_war(1, 0), "itself and the world are ignored");
        assert_ne!(world.checksum(), before, "the checksum sees the stance");
        world.submit(stance(2, 3, 2, true)).unwrap();
        world.step();
        assert!(world.at_war(1, 2), "and war again");
    }

    /// A unit told to move at a pace of a quarter tile a second never goes faster, and saves
    /// and the checksum carry the pace; a plain move afterwards clears it.
    #[test]
    fn paced_moves_hold_their_speed() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(7);
        world.spawn(0, 1, 3.5, 6.5, None).unwrap();
        let order = |tick, sequence, action| Command { tick, player: 0, sequence, action };
        world.submit(order(0, 0, Action::MoveAt { unit: 0, goal: (9, 6), pace: 25 })).unwrap();
        world.step();
        assert_eq!(world.unit(0).unwrap().pace, 25, "the unit keeps its group's pace");
        for _ in 0..40 {
            world.step();
            assert!(world.unit(0).unwrap().speed <= 0.25, "no faster than its pace");
        }
        let tick = world.tick();
        world.submit(order(tick, 1, Action::Move { unit: 0, goal: (3, 6) })).unwrap();
        world.step();
        assert_eq!(world.unit(0).unwrap().pace, 0, "a plain order clears the pace");
    }

    /// A unit walks to a tile and stops; another attacks it until it dies; both peers agree.
    #[test]
    fn units_move_fight_and_die() {
        let (mut first, mut second) = (Fixture::new(), Fixture::new());
        let (mut a, mut b) = (first.world(7), second.world(7));
        for world in [&mut a, &mut b] {
            // The walker is the world's, whose sight is off in a new game: on, to watch its tiles.
            world.set_sight(0, true);
            world.spawn(0, 1, 3.5, 6.5, None).unwrap();
            world.spawn(1, 1, 8.5, 6.5, None).unwrap();
            // A one-sided fight: player 1 is at war with player 0, and player 0 with nobody,
            // so its walker never targets anyone. Forming the teams would make slot 0 everyone's
            // enemy (`FUN_0052df23`), so the test forms them first and keeps its own stances.
            world.set_war(1, 0, true);
            form_keeping_stances(world);
        }
        let (mine, theirs) = (0, 1 << 24);
        let walk = Command {
            tick: 0,
            player: 0,
            sequence: 0,
            action: Action::Move { unit: mine, goal: (5, 6) },
        };
        let fight = Command {
            tick: 2,
            player: 1,
            sequence: 0,
            action: Action::Attack { unit: theirs, target: mine },
        };
        for world in [&mut a, &mut b] {
            world.submit(walk).unwrap();
            world.submit(fight).unwrap();
        }
        for _ in 0..400 {
            crate::digest::assert_alike(&a, &b);
            a.step();
            b.step();
        }
        let (walker, attacker) = (a.unit(mine).unwrap(), a.unit(theirs).unwrap());

        assert!(!walker.alive, "50 hit points at 10 a hit, one hit a second");
        assert_eq!(attacker.order, Order::Idle, "the attacker stops when its target dies");
        assert!(attacker.alive && attacker.hit_points == 50);
        assert_eq!(a.map().visibility(0, 5, 6), 1, "the dead unit's tiles stay explored");
    }

    /// A town center made a building (unit class 2) levels the sloping ground under its 3-tile
    /// footprint to the lowest vertex there, while a fighter changes nothing; the heights go
    /// into the checksum and the save, so a world loaded from the save agrees with the one
    /// saved, and a world that never levelled the ground does not.
    #[test]
    fn buildings_level_the_ground_under_them() {
        let mut first = Fixture::new();
        first.classes[4].unit_class = 2;
        let mut second = Fixture::new();
        second.classes[4].unit_class = 2;
        let (mut a, mut b) = (first.world(3), second.world(3));
        for world in [&mut a, &mut b] {
            for at in 0..13 * 13 {
                assert!(world.map.restore_height(at, (at % 7) as f32 * 0.25 + 0.5));
            }
        }
        let height = |w: &World<'_>, x: u32, y: u32| w.map().vertex_height(x, y).unwrap();
        let before = height(&a, 6, 6);
        a.spawn(0, 1, 6.5, 6.5, None).unwrap();
        assert_eq!(height(&a, 6, 6), before, "a fighter leaves the ground alone");
        assert_eq!(a.checksum(), {
            b.spawn(0, 1, 6.5, 6.5, None).unwrap();
            b.checksum()
        });
        let placed = a.spawn(0, 4, 6.5, 6.5, None).unwrap();
        let lowest = (5..=8)
            .flat_map(|y| (5..=8).map(move |x| (x, y)))
            .map(|(x, y)| height(&b, x, y))
            .fold(f32::MAX, f32::min);
        for y in 5..=8 {
            for x in 5..=8 {
                assert_eq!(height(&a, x, y), lowest, "vertex ({x}, {y}) levelled");
            }
        }
        assert_eq!(a.unit(placed).unwrap().z, lowest + 0.01f32, "a hundredth above its ground");
        for (x, y) in [(4, 4), (9, 6), (6, 9), (4, 8)] {
            assert_eq!(height(&a, x, y), height(&b, x, y), "({x}, {y}) is outside");
        }
        assert_ne!(a.checksum(), b.checksum(), "the heights are checksummed");
        let mut bytes = vec![0u8; 1 << 20];
        let length = crate::save::save(&a, &mut bytes).unwrap() as usize;
        let mut third = Fixture::new();
        third.classes[4].unit_class = 2;
        let mut c = third.world(3);
        for at in 0..13 * 13 {
            assert!(c.map.restore_height(at, (at % 7) as f32 * 0.25 + 0.5));
        }
        crate::save::load(&mut c, &bytes[..length]).unwrap();
        crate::digest::assert_loaded(&c, &mut a);
        assert_eq!(height(&c, 6, 6), lowest);
    }

    /// The starting buildings of a random map are made before the map is the game's, so
    /// `FlattenGroundUnderBuilding_0061d80b` does nothing: a town center stands a thousandth
    /// above its place on ground left sloping. The same building made in play levels it. The point
    /// is its low tile's (`Initialize_005ed24b` moves the centre on by half a side less a half).
    #[test]
    fn a_generated_start_leaves_the_ground_as_it_is() {
        let mut fixture = Fixture::new();
        fixture.classes[4].unit_class = 2;
        let mut world = fixture.world(3);
        for at in 0..13 * 13 {
            assert!(world.map.restore_height(at, (at % 7) as f32 * 0.25 + 0.5));
        }
        let before = world.map.heights().to_vec();
        let ground = world.map.height_at(6.5, 6.5).unwrap();
        let start = world.spawn_facing(0, 4, (6.5, 6.5), None).unwrap();
        assert_eq!(world.map.heights(), &before[..], "still sloping");
        assert_eq!(world.unit(start).unwrap().z, ground + 0.001, "at its place's height");
        let made = world.unit(start).unwrap();
        assert_eq!((made.x, made.y), (7.5, 7.5), "its point names the low tile of three by three");
        assert_eq!(made.corner(3), (6, 6), "that tile");
        let mut played = Fixture::new();
        played.classes[4].unit_class = 2;
        let mut world = played.world(3);
        for at in 0..13 * 13 {
            assert!(world.map.restore_height(at, (at % 7) as f32 * 0.25 + 0.5));
        }
        world.spawn_made(0, 4, (6.5, 6.5)).unwrap();
        assert_ne!(world.map.heights(), &before[..], "levelled in play");
    }

    /// The heights buildings are placed at on sloping ground (0061d80b, 00600d6c): a granary the
    /// mean of its footprint's nine vertices and a hundredth, a farm its place's and a
    /// thousandth, a one-tile building its tile's low vertex, and the camera object its place's;
    /// none of them changes the ground. A farm laid as a site takes its low tile's middle instead
    /// (seed 50004 of the emulator). A building restored from a file levels nothing.
    #[test]
    fn unlevelled_buildings_take_their_own_heights() {
        let mut fixture = Fixture::new();
        let mut building = fixture.classes[4];
        (building.unit_class, building.tile_size) = (2, 2);
        fixture.classes.resize(360, Class::default());
        fixture.classes[42] = building;
        fixture.classes[52] = building;
        building.tile_size = 1;
        fixture.classes[47] = building;
        fixture.classes[359] = building;
        fixture.classes[4].unit_class = 2;
        let mut world = fixture.world(3);
        for at in 0..13 * 13 {
            assert!(world.map.restore_height(at, (at % 13) as f32 * 0.25 + 0.5));
        }
        let before = world.map.heights().to_vec();
        let mut z = |class, at: f32| {
            let id = world.spawn(0, class, at, 6.0, None).unwrap();
            world.unit(id).unwrap().z
        };
        assert_eq!(z(52, 4.0), 1.5 + 0.01f32, "a granary over vertices 3 to 5");
        assert_eq!(z(42, 8.0), 2.5 + 0.001f32, "a farm");
        assert_eq!(z(47, 6.5), 2.0, "a tower at vertex 6");
        assert_eq!(z(359, 6.5), 2.125, "the camera object in its tile's middle");
        // A farm laid as a site stands at the middle of its low tile (3.5), not at its own (4).
        let site = world.spawn_foundation(0, 42, (4.0, 9.0)).unwrap();
        assert_eq!(world.unit(site).unwrap().z, 1.375 + 0.001f32, "a farm's site");
        world.spawn_with_id(0, 4, (6.5, 8.5), None, 77).unwrap();
        assert_eq!(world.map.heights(), before, "the ground is as it was");
    }

    /// A town center trains citizens it can pay for: each costs 10 food and a second, appears
    /// beside the building, and an unaffordable order is refused.
    #[test]
    fn buildings_train_units() {
        let (mut first, mut second) = (Fixture::new(), Fixture::new());
        let (mut a, mut b) = (first.world(5), second.world(5));
        let mut center = 0;
        for world in [&mut a, &mut b] {
            center = world.spawn(0, 4, 6.5, 6.5, None).unwrap();
            world.set_stockpile(0, [0, 0, 25, 0, 0, 0, 0]);
        }
        for sequence in 0..3 {
            let train = Command {
                tick: 0,
                player: 0,
                sequence,
                action: Action::Train { building: center, class: 2 },
            };
            for world in [&mut a, &mut b] {
                world.submit(train).unwrap();
            }
        }
        for _ in 0..100 {
            crate::digest::assert_alike(&a, &b);
            a.step();
            b.step();
        }
        assert_eq!(
            a.player(0).unwrap().stockpile[2],
            5,
            "two citizens paid for; the third refused"
        );
        let citizens: Vec<&Unit> = a.units().iter().filter(|u| u.class == 2).collect();
        assert_eq!(citizens.len(), 2);
        assert!(citizens.iter().all(|c| c.alive && c.owner == 0));
        assert!(
            citizens.iter().all(|c| (c.x - 6.5).abs() <= 2.0 && (c.y - 6.5).abs() <= 2.0),
            "beside the building"
        );
    }

    /// Researching at the town center raises fighters' attack by half its base and doubles
    /// their hit points; a fighter already on the map keeps its share of health. Researching
    /// twice is refused; peers agree.
    #[test]
    fn research_changes_class_stats() {
        let (mut first, mut second) = (Fixture::new(), Fixture::new());
        let (mut a, mut b) = (first.world(9), second.world(9));
        let (mut center, mut fighter) = (0, 0);
        for world in [&mut a, &mut b] {
            center = world.spawn(0, 4, 6.5, 6.5, None).unwrap();
            fighter = world.spawn(0, 1, 9.5, 6.5, Some(25)).unwrap();
        }
        for sequence in 0..2 {
            let research = Command {
                tick: 0,
                player: 0,
                sequence,
                action: Action::Research { building: center, tech: 9100 },
            };
            for world in [&mut a, &mut b] {
                world.submit(research).unwrap();
            }
        }
        for _ in 0..60 {
            crate::digest::assert_alike(&a, &b);
            a.step();
            b.step();
        }
        let upgraded = a.kind(0, 1);
        assert_eq!(upgraded.attack, 15.0, "10 plus half of 10");
        assert_eq!(upgraded.hit_points, 100, "50 plus all of 50");
        assert_eq!(a.unit(fighter).unwrap().hit_points, 50, "half health stays half");
        assert_eq!(a.kind(1, 1).attack, 10.0, "only the researching player gains");
        assert!(a.researched(0, 1));
    }

    /// Epochs (`notes/economy.md` 4.5): the next epoch is refused until two counting techs
    /// are done; then researching it at the town center makes it the player's epoch, and a
    /// tech of that epoch becomes available.
    #[test]
    fn epochs_open_after_counting_techs() {
        let mut fixture = Fixture::new();
        let epoch = crate::techs::Tech {
            id: 1,
            build_milliseconds: 500,
            producers: [4, 0, 0, 0],
            producer_count: 1,
            advance_required: 2,
            ..Default::default()
        };
        let counting = |id| crate::techs::Tech {
            id,
            build_milliseconds: 100,
            producers: [4, 0, 0, 0],
            producer_count: 1,
            counts_toward_next_epoch: true,
            ..Default::default()
        };
        let later = crate::techs::Tech {
            id: 9300,
            epoch: 1,
            producers: [4, 0, 0, 0],
            producer_count: 1,
            ..Default::default()
        };
        fixture.techs.extend([epoch, counting(9400), counting(9500), later]);
        fixture.techs.sort_by_key(|t| t.id);
        let mut world = fixture.world(5);
        let center = world.spawn(0, 4, 6.5, 6.5, None).unwrap();
        let find = |world: &World<'_>, id| *crate::techs::find(world.rules.techs, id).unwrap();
        assert!(!world.available(0, &find(&world, 1)), "no counting tech yet");
        assert!(!world.available(0, &find(&world, 9300)), "a later epoch's tech waits");
        assert!(world.grant(0, 9400) && world.grant(0, 9500));
        assert_eq!(world.player(0).unwrap().epoch_progress[1], 2);
        assert!(world.available(0, &find(&world, 1)));
        let research = Command {
            tick: 0,
            player: 0,
            sequence: 0,
            action: Action::Research { building: center, tech: 1 },
        };
        world.submit(research).unwrap();
        for _ in 0..40 {
            world.step();
        }
        assert_eq!(world.player(0).unwrap().epoch, 1, "the epoch was researched");
        assert!(world.available(0, &find(&world, 9300)));
        assert!(!world.available(0, &find(&world, 1)), "an epoch is researched once");
    }

    /// Idle armed units find enemies in sight on their own and fight to the death; the world
    /// player's units and units of players at peace are left alone.
    #[test]
    fn idle_units_attack_enemies_in_sight() {
        let (mut first, mut second) = (Fixture::new(), Fixture::new());
        let (mut a, mut b) = (first.world(11), second.world(11));
        let mut ids = (0, 0, 0);
        for world in [&mut a, &mut b] {
            let left = world.spawn(0, 1, 5.5, 6.5, Some(10)).unwrap();
            let right = world.spawn(1, 1, 7.5, 6.5, None).unwrap();
            let far = world.spawn(1, 1, 1.5, 6.5, None).unwrap();
            world.set_war(0, 1, true);
            world.set_war(1, 0, true);
            ids = (left, right, far);
        }
        for _ in 0..200 {
            crate::digest::assert_alike(&a, &b);
            a.step();
            b.step();
        }
        assert!(!a.unit(ids.0).unwrap().alive, "player 1's unit saw player 0's, closed and won");
        assert_eq!(a.unit(ids.2).unwrap().order, Order::Idle, "out of sight, it waits");
        assert!(a.unit(ids.1).unwrap().alive);
    }

    /// A player a scenario puts at war with the world's slot 0 (Waterloo does) still leaves the
    /// world's units alone while they leave it alone (`GetTargetWeight_006399ca`, `FUN_0062d611`):
    /// an idle soldier beside a world unit that stands idle never attacks it; once that unit
    /// attacks the soldier, the soldier's scan takes it.
    #[test]
    fn idle_units_leave_the_worlds_units_alone() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(11);
        let tree = world.spawn(0, 1, 5.5, 6.5, None).unwrap();
        let soldier = world.spawn(1, 1, 7.5, 6.5, None).unwrap();
        world.set_war(1, 0, true);
        form_keeping_stances(&mut world);
        assert!(world.at_war(1, 0) && !world.at_war(0, 1), "one side's stance");
        for _ in 0..100 {
            world.step();
            assert_eq!(world.unit(soldier).unwrap().order, Order::Idle, "the world's unit idles");
        }
        let at = world.units().iter().position(|u| u.id == tree).unwrap();
        world.unit_mut(u32::try_from(at).unwrap()).order = Order::Attack { target: soldier };
        for _ in 0..10 {
            world.step();
        }
        let answered = world.unit(soldier).unwrap().order;
        assert_eq!(answered, Order::Attack { target: tree }, "an attacker is taken");
    }

    /// The combat handicap (`FamilyDamageFactor_004d5f2c`): with player 1 a person, easy makes
    /// its hits on the computer player 2 stronger and 2's hits on it weaker, hard the reverse,
    /// and medium nothing; two computer players, two people, and the world, whose own player
    /// answers as a person's, never; a level past hard is easy (00524ce5).
    #[test]
    fn the_handicap_follows_the_level() {
        use crate::combat::Handicap::{None as Even, Stronger, Weaker};
        let mut fixture = Fixture::new();
        fixture.players = 4;
        let mut world = fixture.world(1);
        assert_eq!(world.handicap(1, 2), Even, "level 1 by default");
        crate::crowding::tests::played_by_computer(&mut world, 2);
        assert!(world.is_human(0) && world.is_human(1) && world.is_human(3), "people");
        world.set_handicap_level(0);
        assert_eq!((world.handicap(1, 3), world.handicap(3, 1)), (Even, Even), "people");
        crate::crowding::tests::played_by_computer(&mut world, 3);
        assert_eq!((world.handicap(1, 2), world.handicap(2, 1)), (Stronger, Weaker));
        assert_eq!((world.handicap(2, 3), world.handicap(3, 2)), (Even, Even), "computers");
        assert_eq!((world.handicap(0, 2), world.handicap(2, 0)), (Even, Even), "the world");
        world.set_handicap_level(1);
        assert_eq!((world.handicap(1, 2), world.handicap(2, 1)), (Even, Even), "medium");
        world.set_handicap_level(2);
        assert_eq!((world.handicap(1, 2), world.handicap(2, 1)), (Weaker, Stronger));
        world.set_handicap_level(3);
        assert_eq!(world.handicap_level(), 0, "a level past hard");
        let class = world.rules.classes[1];
        let even =
            world.rules.combat.damage(&class, &class, 1.0, Even, crate::combat::Stance::Enemy);
        let strong =
            world.rules.combat.damage(&class, &class, 1.0, Stronger, crate::combat::Stance::Enemy);
        assert!(strong > even, "a stronger hit: {strong} over {even}");
    }

    /// Checks freezing: the same standoff as above, with player 0's unit frozen, ends with
    /// nobody hurt, because a frozen unit is no target and does nothing: its player's order
    /// waits. Thawed, it is a target again and the fight is lost as before.
    #[test]
    fn frozen_units_hold_still_and_are_spared() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(11);
        let left = world.spawn(0, 1, 5.5, 6.5, Some(10)).unwrap();
        let right = world.spawn(1, 1, 7.5, 6.5, None).unwrap();
        world.set_war(0, 1, true);
        world.set_war(1, 0, true);
        let index = world.index_of(left).unwrap();
        world.freeze(index, true);
        world.order_attack(0, left, right);
        for _ in 0..200 {
            world.step();
        }
        let (frozen, other) = (*world.unit(left).unwrap(), *world.unit(right).unwrap());
        assert!(frozen.alive && frozen.frozen);
        assert_eq!(frozen.hit_points, 10, "nobody attacked the frozen unit");
        assert_eq!(frozen.order, Order::Attack { target: right }, "the order waits (004bf2d7)");
        assert_eq!(other.hit_points, world.kind(1, 1).hit_points, "nor did it attack");
        world.freeze(index, false);
        for _ in 0..200 {
            world.step();
        }
        assert!(!world.unit(left).unwrap().alive, "thawed, it is a target again");
    }

    /// Checks held units (off the map): an enemy at war, ordered to attack one, gives up, it refuses orders, and its owner
    /// sees nothing from it; it still belongs to its owner and joins the checksum.
    #[test]
    fn held_units_stand_nowhere() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(11);
        let before = world.checksum();
        let held = world.spawn_held(0, 1, Some(10), 5).unwrap();
        assert_ne!(world.checksum(), before, "a held unit is state");
        assert_eq!(world.map().visibility(0, 0, 0), 0, "it sees nothing");
        let enemy = world.spawn(1, 1, 5.5, 6.5, None).unwrap();
        world.set_war(0, 1, true);
        world.set_war(1, 0, true);
        world.order_attack(1, enemy, held);
        world.order_move(0, held, (3, 3));
        for _ in 0..200 {
            world.step();
        }
        let unit = *world.unit(held).unwrap();
        assert!(unit.alive && unit.held && unit.owner == 0);
        assert_eq!(unit.hit_points, 10, "nobody can reach it");
        assert_eq!(unit.order, Order::Idle, "it took no order");
        assert_eq!(world.unit(enemy).unwrap().order, Order::Idle, "the attack ended");
    }

    /// Builds a town center with `builders` scripted citizens and returns the ticks until it is
    /// finished, checking the wood is paid.
    fn build_with(builders: u32) -> u32 {
        let mut ticks = None;
        crate::behavior::citizens::tests::with_fixture(
            |_| {},
            |world| {
                world.set_stockpile(0, [0, 0, 0, 15, 0, 0, 0]);
                let citizens: Vec<u32> = (0..builders)
                    .map(|i| world.spawn(0, 2, 4.5, 4.5 + i as f32, None).unwrap())
                    .collect();
                let build = Action::Build { unit: citizens[0], class: 4, tile: (5, 5) };
                world.submit(Command { tick: 0, player: 0, sequence: 0, action: build }).unwrap();
                let site = |w: &World<'_>| {
                    w.units()
                        .iter()
                        .find(|u| u.class == 4)
                        .map(|u| (u.id, u.foundation, u.hit_points))
                };
                for tick in 0..800 {
                    if tick == 1 {
                        let (id, _, _) = site(world).expect("the foundation is laid");
                        for (sequence, helper) in (1..).zip(&citizens[1..]) {
                            let action = Action::Construct { unit: *helper, target: id };
                            world.submit(Command { tick: 1, player: 0, sequence, action }).unwrap();
                        }
                    }
                    if site(world).is_some_and(|(_, foundation, _)| !foundation) {
                        assert_eq!(world.player(0).unwrap().stockpile[3], 5, "10 wood paid");
                        assert_eq!(site(world).unwrap().2, 600, "finished at full health");
                        ticks = Some(tick);
                        return;
                    }
                    world.step();
                }
            },
        );
        ticks.expect("the town center was never finished")
    }

    /// Two builders finish sooner than one (`T(n) = build × 3 / (n + 2)`).
    #[test]
    fn citizens_build_foundations() {
        let (one, two) = (build_with(1), build_with(2));
        assert!(two < one, "two builders ({two} ticks) beat one ({one})");
        assert!(one >= 180, "one builder needs at least the nine-second build time");
    }

    /// A foundation stands on its tiles as its order runs, not from the tick's end
    /// (`CreateBuildingFoundation_0062ef8a` ends with its player's slot 1 and
    /// `FlushQueuedPlacements` 0053b8ac): a citizen on its ground is in contact with it, and so
    /// pushed, in that tick, and it waits for the active list. What another player made before
    /// it is placed with it, and goes on waiting to be added.
    #[test]
    fn a_foundation_meets_who_stands_there_at_once() {
        crate::behavior::citizens::tests::with_fixture(
            |fixture| {
                for (class, radius) in [(2, 0.5), (4, 2.0)] {
                    fixture.classes[class].path_obstacle = true;
                    fixture.classes[class].inner_collision_sphere = radius;
                }
            },
            |world| {
                world.set_stockpile(0, [0, 0, 0, 15, 0, 0, 0]);
                let builder = world.spawn(0, 2, 4.5, 4.5, None).unwrap();
                let carrier = world.spawn(0, 2, 5.5, 5.5, None).unwrap();
                world.step();
                world.begin_commands(&mut |_| {});
                let other = world.spawn(1, 2, 8.5, 6.5, None).unwrap();
                let action = Action::Build { unit: builder, class: 4, tile: (5, 5) };
                world.apply(Command { tick: 1, player: 0, sequence: 0, action });
                let site = world.units().iter().find(|u| u.class == 4).copied().expect("laid");
                assert!(site.foundation && site.listed != 0, "on its tiles");
                assert_ne!(site.activation, 0, "asked to join");
                let carrier = world.index_of(carrier).unwrap();
                let site = world.index_of(site.id).unwrap();
                assert!(world.contacts_listed(carrier).any(|at| at == site), "in contact");
                let other = world.unit(other).copied().unwrap();
                assert!(other.listed != 0 && other.activation == 0, "placed, not yet added");
                world.step();
                let other = world.index_of(other.id).unwrap();
                assert_ne!(world.units()[crate::map::index(other)].activation, 0, "added");
            },
        );
    }

    /// The tick's order (`notes/parity.md` 5.2): the clock advances before anything in the tick
    /// reads it, and the computer players and triggers run before the victory check, so a
    /// player whose last unit they remove loses in that same tick. Checked from inside
    /// `step_with`'s hook.
    #[test]
    fn players_run_before_the_victory_check() {
        let mut fixture = Fixture::new();
        fixture.players = 3;
        fixture.classes[1].keeps_player_alive = true;
        let mut world = fixture.world(1);
        world.set_conquest(true);
        world.spawn(1, 1, 3.5, 3.5, None).unwrap();
        world.spawn(2, 1, 8.5, 8.5, None).unwrap();
        world.spawn(2, 1, 9.5, 8.5, None).unwrap();
        let mut seen = None;
        world.step_with(&mut |w| {
            seen = Some(w.tick());
            w.remove(0);
        });
        assert_eq!(seen, Some(1), "tick 0 reads one tick of time");
        assert_eq!(world.tick(), 1);
        assert!(world.player(1).unwrap().defeated, "defeated in the tick it lost its last unit");
        assert!(world.over() && world.player(2).unwrap().won, "and the game ended there");
    }

    /// The wind's walk is worked on the x87 stack from the unstored draw and stored once
    /// (00547c0f..00547c24): over states from the fixture's seed, find one where storing the draw
    /// first or rounding each step to `f32` gives another bearing, and check the world gives the
    /// unstored one there.
    #[test]
    fn the_wind_walks_by_the_unstored_draw() {
        use crate::scalar::X87;
        use rts_engine::random::Random;
        let mut fixture = Fixture::new();
        let mut world = fixture.world(3);
        let yaw = 0.3f32;
        let milliseconds = world.step.milliseconds;
        let mut probe = Random::with_state(world.random.state());
        let mut split = false;
        for _ in 0..65_536 {
            let state = probe.state();
            let (mut stored, mut unstored) = (probe, probe);
            let drawn = stored.generate();
            let rounded = yaw + (drawn + drawn - 1.0) * milliseconds * WIND_TURN;
            let u = unstored.quotient();
            let exact = ((u + u - 1.0) * milliseconds * WIND_TURN + X87::load(yaw)).store();
            if rounded != exact {
                split = true;
                world.random = Random::with_state(state);
                world.wind_yaw = yaw;
                world.turn_wind();
                assert_eq!(world.wind_yaw(), exact, "the unstored walk");
                assert_eq!(world.random, unstored, "one draw");
                break;
            }
            probe.next_in_series();
        }
        assert!(split, "the search found a draw that rounding moves");
    }
}
