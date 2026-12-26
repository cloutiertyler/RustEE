//! The original's saved games (and scenarios, which share their container) into a world
//! (`notes/saved-games-format.md`).
//!
//! A saved game is a scenario file written mid-game: the same header and chunks, the same
//! loaders (`LoadSavedGameFile_0053dfe7` restores the header, then dispatches every chunk by
//! kind through `FUN_0053db9c`). What play changes shows in the same fields a scenario sets: the
//! physics chunk's game clock, the world chunk's settings, each player's stockpile, epochs,
//! stances and tech tree, and each unit's tile, id and health. This module applies those to a
//! world built from the file's map:
//!
//! 1. the clock, before anything is placed ([`World::resume_clock`]), and for a game saved in
//!    play the generator's state ([`World::resume_random`]);
//! 2. every unit with its id and health, those off the map held;
//! 3. every player: stances, stockpile, epochs, disabled and obsolete techs, then the
//!    researched techs (`notes/economy.md` 4.6, steps 1 to 3);
//! 4. the world chunk's settings: population limit, wonders needed, victory allowed;
//! 5. each complex unit's current goal, as the port's order ([`World::resume_order`]);
//! 6. the rest of each complex unit's record the port keeps (`crate::restore`): references,
//!    timers, flags, the goals queued behind the current one and a building's rally points.
//!
//! What the port does not restore yet (waypoints, goals in progress, the computer players' plans,
//! calamities in play) is listed in the note.

use crate::world::World;
use scenario::physics::Physics;
use scenario::players::{OFF_MAP, Unit as SavedUnit};
use scenario::world::Settings;

/// The game milliseconds one of the port's ticks stands for.
const TICK_MILLISECONDS: f32 = crate::time::TICK_MILLISECONDS as f32;
const _: () = assert!(crate::time::TICK_MILLISECONDS == 50, "the port's fixed step");

/// What [`load`] did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Loaded {
    /// Units and projectiles of the records past the players in use, which are left out.
    pub set_aside: u32,
    /// The tick the world's clock was set to.
    pub tick: u32,
    /// Units placed on the map, and units held off it (garrisoned, carried).
    pub placed: u32,
    pub held: u32,
    /// Units the world refused (an unknown class or player, a tile off the map, no room).
    pub refused: u32,
    /// Researched techs granted, epochs aside.
    pub granted: u32,
    /// Units whose current goal (the front of goal queue 0) became the port's order, and those
    /// whose goal has no order the port can give: a patrol, a calamity cast, a target gone.
    pub resumed: u32,
    pub dropped: u32,
    /// Whether the generator's state was taken from the file (a game saved past time 0).
    pub random_resumed: bool,
    /// Units killed as the game starts because what held them could not (`notes/players.md`
    /// 9.5, `EEPlayer::KillStrandedUnits` 00557585).
    pub stranded: u32,
    /// The towns founded and the herds listed as each player was made, which take the map's
    /// serials in that order.
    pub numbered: crate::record_serials::Turns,
    /// The herds the file's players held (`EEPlayer::Load` step 20, `crate::herd_load`).
    pub herds: u32,
    /// The airplanes the file's air traffic controls held queued (step 12).
    pub queued: u32,
    /// The computer players whose managers' state was taken from the file
    /// (`computer::loaded`).
    pub computers: u32,
    /// Their attack groups placed, their sub-groups placed, and the sub-groups the port could
    /// not keep (`computer::groups::load`).
    pub groups: [u32; 13],
    /// Units put back aboard the transport or airport whose occupant list holds them
    /// (`crate::carried_load`).
    pub carried: u32,
    /// The rest of each complex unit's record put back (`crate::restore`).
    pub restored: crate::restore::Restored,
    /// Projectiles in flight and their remains put back (`crate::shot_entries`), and those the
    /// port leaves out (an attack goal on a unit saved dead, or no room).
    pub projectiles: u32,
    pub left_projectiles: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoadError {
    /// The players chunk does not read.
    Players(scenario::Error),
    /// The physics chunk's clock is not a time play reaches.
    Clock,
    /// More units name a holder than [`HELD_MAX`].
    TooManyHeld,
}

/// The most units a file may have that name a holder; the campaigns have 190 in all, and a game
/// with a fleet of full transports and airfields for every player some thousands.
pub const HELD_MAX: usize = 8192;

/// The port's tick for the original's game clock (`EEPhysics+0x94`, milliseconds): whole 50 ms
/// steps, rounded down, as at the standard step ([`tick_at`] for another).
pub fn tick_of(physics: &Physics) -> Option<u32> {
    let tick = tick_at(physics, TICK_MILLISECONDS);
    assert!(tick.is_none_or(|t| t < crate::time::TICK_MAX / 2), "below the bound tick_at keeps");
    tick
}

/// The port's tick for the original's game clock at a step of `step_milliseconds`: whole
/// steps, rounded down (`notes/world.md` 6.5). The clock itself is resumed exactly
/// ([`World::resume_game_clock`]); the tick only counts the steps for the port's stamps.
pub fn tick_at(physics: &Physics, step_milliseconds: f32) -> Option<u32> {
    assert!(step_milliseconds > 0.0, "a step");
    let milliseconds = physics.game_milliseconds;
    let clocks = 0.0..crate::time::CLOCK_MILLISECONDS_MAX;
    if !milliseconds.is_finite() || !clocks.contains(&milliseconds) {
        return None;
    }
    // The clock is one `f32` sum of the step a tick (`+0x94`, as `Clock::advance`), which past
    // 2^24 ms no longer counts the steps exactly: a game played at one step from the start
    // reaches its clock in a whole number of those sums, and that number is its tick.
    if let Some(tick) = steps_summed(milliseconds, step_milliseconds) {
        return Some(tick);
    }
    // Otherwise (the speed changed in play) whole steps of the clock, in `f64`, which holds both
    // exactly and divides without rounding a clock just short of a step up to it (an `f32`
    // quotient past 262,144 steps of 75 ms has a spacing of 1/32).
    let ticks = f64::from(milliseconds) / f64::from(step_milliseconds);
    let bound = f64::from(crate::time::TICK_MAX / 2);
    if ticks >= bound {
        return None;
    }
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "checked above")]
    let tick = ticks as u32;
    assert!(tick < crate::time::TICK_MAX, "inside the clock's range");
    assert!(ticks >= 0.0, "a clock that ran forward");
    Some(tick)
}

/// How many `f32` sums of `step` from 0 make `milliseconds` exactly, as the game clock adds the
/// step each tick; `None` when no number does (the clock passes it, or stops growing).
fn steps_summed(milliseconds: f32, step: f32) -> Option<u32> {
    assert!(step > 0.0 && step.is_finite(), "a step");
    let mut clock = 0.0f32;
    for tick in 0..crate::time::TICK_MAX / 2 {
        if clock == milliseconds {
            return Some(tick);
        }
        let next = clock + step;
        if clock > milliseconds || next == clock {
            return None;
        }
        clock = next;
    }
    None
}

/// Builds the file's state into `world`, which holds its map and nothing else yet. `physics`
/// and `settings` are the file's multiplayer (8) and world (7) chunks, when it has them.
///
/// The load runs with the loading flag up (`DAT_00918e98`, as `SetUpGameFromFile_004ceb70` and
/// `LoadSavedGame_00540d3b` raise it), so it records no statistic; each player's are the file's
/// (`EEPlayer::Load` step 9). The game's start follows with the flag down.
pub fn load(
    world: &mut World<'_>,
    players_chunk: &[u8],
    physics: Option<&Physics>,
    settings: Option<&Settings<'_>>,
) -> Result<Loaded, LoadError> {
    load_named(world, players_chunk, (physics, settings), false)
}

/// The scenario extension (`DAT_00919718`, the extension the scenario screens and the campaigns'
/// lists append), which `EEIsScenarioFile` (0053db0c) compares a file name's end with.
pub const SCENARIO_EXTENSION: &str = ".scn";

/// Whether `name` is a scenario's file by its extension, as `EEIsScenarioFile` (0053db0c) asks:
/// its last letters, as many as the extension has, lowered, equal to the extension.
pub fn is_scenario_file(name: &str) -> bool {
    let length = SCENARIO_EXTENSION.len();
    let tail = name.len().checked_sub(length).and_then(|at| name.get(at..));
    let scenario = tail.is_some_and(|t| t.eq_ignore_ascii_case(SCENARIO_EXTENSION));
    assert!(!scenario || name.len() >= length, "the extension fits in the name");
    assert!(SCENARIO_EXTENSION.starts_with('.'), "an extension with its dot");
    scenario
}

/// [`load`] for a file the game names, as `EEGameStateLoader::Load` (0053dee3) loads one: it
/// raises `DAT_009198c8` while the file loads when the name is a scenario's
/// ([`is_scenario_file`]), and lowers it after. That flag makes `EEComplexUnit::Restore`
/// (005e191d) give every complex unit its class's model scale whatever the file stored (a saved
/// game's stored scale stands unless it is 0), and the scenario manager drop its extra effects
/// (`IsSkippingExtraEffects_0053db96`, `notes/scenario-triggers-format.md`). The rest of `Load`
/// opens the file and reads it into memory (`FSMemoryFile::Load`), which the caller does, and
/// hands it to `LoadSavedGameFile_0053dfe7`, this load.
pub fn load_named(
    world: &mut World<'_>,
    players_chunk: &[u8],
    (physics, settings): (Option<&Physics>, Option<&Settings<'_>>),
    scenario_file: bool,
) -> Result<Loaded, LoadError> {
    assert_eq!(world.tick(), 0, "a fresh world");
    assert!(world.units().is_empty(), "nothing placed yet");
    // A scenario's game, whatever the header says (`SetUpGame` 00525f8d); a saved game's caller
    // gives it its header's flag.
    if scenario_file {
        world.set_scenario_game(true);
    }
    world.set_loading(true);
    let loaded = load_file(world, players_chunk, (physics, settings), scenario_file);
    // `CreatePlayers_0052f327`'s second pass: a computer seat a person took becomes a human
    // player (`crate::seated`), after every player's tree has started and the file's generator
    // word is back.
    if loaded.is_ok() {
        let places = saved_places(world, players_chunk).map_err(LoadError::Players)?;
        world.replace_seated_computers(&places);
    }
    world.set_loading(false);
    let loaded = loaded?;
    // Each player's record restored its next serial with it, before anything the start makes.
    restore_serials(world, players_chunk)?;
    set_up(world, players_chunk, physics, loaded)
}

/// The rest of [`load_named`]. No step of the original's path asks the clock, so a scenario and a
/// game saved in play are set up alike: `CreatePlayers_0052f327` has put every record back, and
/// `SetUpGame_0052e7c8` then gives its orders over the records, under the loading flag
/// (`SetUpGameFromFile_004ceb70` lowers it after), in this order:
///
/// 1. the pending paths are asked for again (0053115b);
/// 2. each player from 1 refreshes its towns' groups (slot 36) or, a computer player, restarts
///    its AI (slot 55), whose pooled units are sent off with their draws;
/// 3. the units' ratios meet their maxima (`NotifyPlayersLoaded` 00531079), and the units whose
///    patrol did not resolve take their town's (`CreatePatrolGroupsForUnits` 0055c631). That is
///    every patrol on a town's group: no save holds the path points (the records of a hundred
///    thousand units of the user's games have none), so each town makes its group anew as the
///    file loads, with its draws ([`World::refresh_loaded_town_groups`]);
/// 4. the start: the towns, the computer players again and the active list;
/// 5. the stranded units' deaths ([`kill_stranded`]).
fn set_up(
    world: &mut World<'_>,
    players_chunk: &[u8],
    physics: Option<&Physics>,
    loaded: Loaded,
) -> Result<Loaded, LoadError> {
    assert!(!world.recording.loading, "the records are in");
    world.set_loading(true);
    let restored = crate::restore::restore(world, players_chunk);
    // The loaded goals were made by the plain constructor (00628755), which raises no crowding
    // count; the port's orders raised some, so each unit takes its record's (`crate::crowding`).
    // Likewise each player's war state and attack goal count are the load's
    // (`EEUGAttackUnit::RepairPointers` 0060b3ee, `crate::war`).
    let crowding = crate::restore_state::restore_crowding(world, players_chunk);
    let wars = world.restore_wars(players_chunk);
    world.set_loading(false);
    let mut restored = restored.map_err(LoadError::Players)?;
    crowding.map_err(LoadError::Players)?;
    wars.map_err(LoadError::Players)?;
    // Every unit on its tiles, and its contacts, now that a site knows whether it has begun.
    world.relist_loaded_units();
    // A game saved after its end stays ended (the physics' stop byte).
    world.resume_end(physics.is_some_and(|p| p.ended));
    // The saved ratios against the maxima the techs and wonders have made; a caller that sets
    // civilizations converts them again.
    world.convert_loaded_ratios(players_chunk).map_err(LoadError::Players)?;
    let fields = scenario::players_fields::read(players_chunk).map_err(LoadError::Players)?;
    world.reissue_loaded_paths(&fields, &loaded.numbered).map_err(LoadError::Players)?;
    if !world.as_saved {
        world.set_loading(true);
        world.set_up_players(players_chunk);
        let given = crate::restore::patrols_at_set_up(world, players_chunk);
        world.set_loading(false);
        restored.town_patrols = given.map_err(LoadError::Players)?;
        // The file's animals in no herd stay so: only `RestartLoadedGame_0065f4c6` gathers them
        // (`EEPlayer::AssignHerds` 005560c3), and it is the scenario editor's way into play
        // (message 0x415, posted by the editor's load thread alone, 00562fc9).
        world.start_loaded_game(players_chunk);
        world.reserve_town_point_serials();
    }
    // Every town's near-water flag (`EEPlayer::RestartTowns` 00559117), and the joins switched on
    // (`RestartLoadedGame_0065f4c6`, `crate::town_list`).
    world.restart_towns();
    // The stranded last of all (`KillStrandedUnits` 00557585 at the end of 0052e7c8): until then
    // they are asked for their paths again, stand in others' way and fill groups as any unit does.
    world.set_loading(true);
    let stranded = kill_stranded(world, players_chunk);
    world.set_loading(false);
    let stranded = stranded?;
    world.start_towns();
    world.hold_contact_points();
    world.hold_builders();
    assert_eq!(world.tick(), loaded.tick, "the clock is the file's");
    assert_eq!(world.units().len(), (loaded.placed + loaded.held) as usize, "every unit counted");
    Ok(Loaded { restored, stranded, ..loaded })
}

/// [`load`]'s part under the loading flag: the clock, the units, the players and their goals.
fn load_file(
    world: &mut World<'_>,
    players_chunk: &[u8],
    (physics, settings): (Option<&Physics>, Option<&Settings<'_>>),
    scenario_file: bool,
) -> Result<Loaded, LoadError> {
    // The file's game speed decides the step its clock is counted in (`apply_settings`).
    let speeds = crate::time::SPEED_MIN..=crate::time::SPEED_MAX;
    let speed = settings.map(|s| s.game_speed).filter(|s| speeds.contains(s));
    let step = speed.map_or(*world.time_step(), |s| world.time_step().with_speed(s));
    let tick =
        physics.map_or(Some(0), |p| tick_at(p, step.milliseconds)).ok_or(LoadError::Clock)?;
    // Read once before anything changes, so a bad chunk leaves the world as it was.
    crate::load_room::check(players_chunk).map_err(LoadError::Players)?;
    let (mut computer_kinds, mut levels) = (0u32, [None; crate::world::PLAYER_COUNT_MAX]);
    let (mut units, mut projectiles) = (world.units().len(), 0usize);
    let summary = scenario::players::read(
        players_chunk,
        &mut |player| {
            let level = levels.get_mut(crate::map::index(player.index));
            if let (Some(computer), Some(level), 1..) = (&player.computer, level, player.index) {
                computer_kinds |= 1 << player.index;
                *level = Some(computer.difficulty);
            }
        },
        &mut |unit| {
            let shot = crate::shot_entries::is_projectile(world, unit.class_id) && unit.complex;
            projectiles += usize::from(shot);
            units += usize::from(!shot);
        },
    )
    .map_err(LoadError::Players)?;
    // A file with more of either than the port keeps is refused whole: a game that left some out
    // would part from the other peers'.
    if units > world.units_most() || projectiles > crate::shots::SHOTS_MAX {
        return Err(LoadError::Players(scenario::Error::TooLarge));
    }
    // Its computer players are the records of the computer kind (`CreateGame_0052599b`).
    world.set_computer_kinds(computer_kinds);
    // Each plays at the difficulty its record holds, whatever the game's: the constructor sets
    // the game's (00431697) and `EEComputerPlayer::Load` (004321de) reads `+0xba4` over it.
    for (player, level) in (0u8..).zip(levels) {
        if let Some(level) = level {
            world.ai_variables.set_difficulty(player, level);
        }
    }
    // The players in use (the header's second word, `DAT_009183cc`): the original holds that
    // many players, whatever room the file has.
    world.set_players_in_use(summary.players_in_use);
    world.resume_clock(tick);
    // The game clock itself, which the ticks above only approximate when the file was saved at
    // another speed or rate: the original resumes `+0x94` as written.
    if let Some(physics) = physics {
        world.resume_game_clock(physics.game_milliseconds);
        // The area effects' beat goes on from the file's accumulator (`+0x9c`).
        world.resume_area_beat(physics.area_beat_milliseconds);
        // The civilization timer's flags (`+0xe3..+0xe5`).
        world.resume_civilization_timer(physics.civilization_timer);
    }
    let random = physics.filter(|p| p.game_milliseconds > 0.0).map(|p| p.random_state);
    let mut loaded = Loaded { tick, random_resumed: random.is_some(), ..Loaded::default() };
    // The upgrades come before the units in each player's record (steps 2 and 3), so the units
    // are placed, and see, with their classes' upgraded stats.
    restore_upgrades(world, players_chunk)?;
    // And so does who shares whose sight, by which the units lay theirs.
    let mut ally = |player: scenario::players::Player<'_>| restore_alliances(world, &player);
    scenario::players::read(players_chunk, &mut ally, &mut |_| {}).map_err(LoadError::Players)?;
    // A projectile's record is a shot or its remains (`crate::shot_entries`), placed on the
    // world's list in its turn as the units are.
    let past = u32::from(world.players_in_use())..u32::from(world.player_count());
    let mut place = |unit: SavedUnit| {
        // A record past the players in use never enters the world: `CreatePlayers_0052f327`
        // deletes it without its units having been queued for the map (`notes/players.md` 10.7).
        if past.contains(&unit.owner) {
            loaded.set_aside += 1;
            return;
        }
        if crate::shot_entries::is_projectile(world, unit.class_id) && unit.complex {
            if !world.place_loaded_projectile(&unit) {
                loaded.left_projectiles += 1;
            }
            return;
        }
        match spawn(world, &unit, scenario_file) {
            Some(true) => loaded.held += 1,
            Some(false) => loaded.placed += 1,
            None => loaded.refused += 1,
        }
    };
    scenario::players::read(players_chunk, &mut |_| {}, &mut place).map_err(LoadError::Players)?;
    // A game saved in play goes on from the generator's live state (`RTSPhysics::Restore` puts it
    // back in `+0x18`) with the whole file read, before `CreatePlayers_0052f327` makes the
    // players of it: so the players' starts below, the first that draw, draw from it, whatever
    // placing the units drew here. A scenario's word also survives in the original, whose load
    // runs after the start message's seed (`notes/parity.md` 7.9); callers that want the
    // original's start seed the world from it (`cargo parity`), so a file at time 0 keeps the
    // world's seed here.
    if let Some(state) = random {
        world.resume_random(state);
    }
    let mut granted = 0u32;
    let mut start = |player: scenario::players::Player<'_>| granted += start_player(world, &player);
    scenario::players::read(players_chunk, &mut start, &mut |_| {}).map_err(LoadError::Players)?;
    loaded.granted = granted;
    restore_records(world, players_chunk)?;
    // Who shares the population limit is counted once every record says who is out
    // (`SetPlayerCount_005311f1` in 0052e7c8, asking `+0x467` and `+0xa30`, 00556a76): whoever
    // had left when the game was saved has no share.
    world.count_for_shares();
    // The chains' links, once every unit exists (`ResolveReferences` 005e6024): a gate's parts.
    // Every unit is linked before any takes the action its place gives it.
    let mut link = |unit: SavedUnit| {
        let links = unit.links;
        if links.container != u32::MAX || links.next != u32::MAX {
            world.link_loaded(unit.unit_id, links.container, links.next);
        }
    };
    scenario::players::read(players_chunk, &mut |_| {}, &mut link).map_err(LoadError::Players)?;
    let mut settle = |unit: SavedUnit| {
        world.settle_loaded_part(unit.unit_id);
        world.restart_ended_animation(unit.unit_id);
    };
    scenario::players::read(players_chunk, &mut |_| {}, &mut settle).map_err(LoadError::Players)?;
    // `ResolveReferences` also counts each finished wonder by class and grants its power, after
    // step 24's healing countdown, which a granted healing power sets full again.
    world.register_loaded_wonders();
    // The world chunk's last town id is the world's before the players are made: `EEWorld::SetUpGame`
    // (0052e7c8) copies the record's `+0x4f4` to `+0xb6c` before it calls `CreatePlayers_0052f327`,
    // so the towns rebuilt there take the ids after the file's counter, and the counter ends past
    // them (`crate::world_options`).
    if let Some(settings) = settings {
        let options = world.options();
        world.set_options(crate::world_options::WorldOptions {
            town_counter: settings.town_counter,
            ..options
        });
    }
    // Each player from 1 offers its units to its towns, in its list's order (`EEPlayer::Update`
    // 0055a091, before the herds; `crate::town_list`).
    loaded.numbered = world.build_towns_after_load();
    // Then that `Update` counts afresh the units that keep each player in (slot 2, 005554fb, at
    // 0055a27f; `crate::keep_alive`): the word the file holds is never read.
    world.recount_keepers();
    // The population with them (`+0xb10`), which leaves out whoever stands with no hit points.
    world.recount_population();
    // Each player's herds (step 20), put back once every unit exists
    // (`EEHerd::RestoreAfterLoad_0049e6df`, `crate::herd_load`).
    let fields = scenario::players_fields::read(players_chunk).map_err(LoadError::Players)?;
    loaded.herds = world.restore_herds(&fields);
    // `RegisterHerds` (00556d0d) numbers every herd of the list, whatever it holds.
    for (turn, player) in loaded.numbered.iter_mut().zip(fields.players.iter()) {
        turn.herds = u32::try_from(player.player.objectives.iter().count()).expect("a file's");
    }
    // And the airplanes' airports, with their queues (step 12, `crate::traffic_load`).
    world.restore_home_airports(&fields);
    loaded.queued = world.restore_air_traffic(&fields);
    world.restore_air_words(&fields);
    // Then the end of that `Update`: each player's towns with no group, from the last, make
    // their patrol points, with their draws (`RefreshPatrolGroup` 004a7054 at 0055a48b;
    // `crate::start`). So do those of a game saved in play, whose file has no path point for
    // `FindPatrolGroup` (004a6cb4) to find a group by.
    if !world.as_saved {
        // Each computer player's air sub-groups draw after its towns' points, in its own turn.
        world.count_repair_draws(&fields);
        world.refresh_loaded_town_groups();
    }
    let drawn = world.random_state();
    // The computer players' managers, once every unit exists (`EEComputerPlayer::Load` and the
    // repair pass, slot 8 0043d8ed; `computer::loaded`).
    (loaded.computers, loaded.groups) = world.load_computers(&fields);
    // The units aboard their holders, as `ResolveReferences` points them (`crate::carried_load`).
    loaded.carried = world.restore_carried(players_chunk).map_err(LoadError::Players)?;
    if let Some(settings) = settings {
        apply_settings(world, settings);
    }
    // The projectiles, whose goals name their targets and launchers by id
    // (`crate::shot_entries`).
    loaded.projectiles = world.restore_projectiles(&fields);
    // Goals last, as `RepairPointers` runs once every unit exists: a goal names its target by id.
    let (mut resumed, mut dropped) = (0u32, 0u32);
    let mut resume = |unit: SavedUnit| match unit.goal.map(|g| resume_goal(world, &unit, g)) {
        Some(true) => resumed += 1,
        Some(false) => dropped += 1,
        None => {}
    };
    scenario::players::read(players_chunk, &mut |_| {}, &mut resume).map_err(LoadError::Players)?;
    (loaded.resumed, loaded.dropped) = (resumed, dropped);
    // Nothing more draws before the set-up in the original, whose goals come with their units'
    // records: what an order drew is taken back.
    if let Some(state) = random {
        world.resume_random(if world.as_saved { state } else { drawn });
    }
    assert_eq!(world.tick(), tick, "the clock is the file's");
    assert!(world.recording.loading, "under the loading flag");
    Ok(loaded)
}

/// Each player's scenario variables, statistics and other records as the file holds them
/// (`EEPlayer::Load` steps 1, 9 and those of `restore_player_records`, `notes/players.md` 12):
/// the ten words at `+0xa44`, and the statistics' rows
/// (`EEPlayerStatistics::Restore` 0055de34) it lists, in order, over the cleared ones. A file
/// listing more rows than the 31 a player has is refused (the original would write past them).
fn restore_records(world: &mut World<'_>, players_chunk: &[u8]) -> Result<(), LoadError> {
    use crate::statistics::STATISTIC_COUNT;
    let chunk = scenario::players_fields::read(players_chunk).map_err(LoadError::Players)?;
    let mut restored = 0u32;
    for (slot, player) in (0u8..).zip(chunk.players.iter()) {
        if world.player(slot).is_none() {
            continue;
        }
        let rows = player.player.statistics.rows;
        if crate::map::index(rows.count()) > STATISTIC_COUNT {
            return Err(LoadError::Players(scenario::Error::Malformed));
        }
        let words = player.player.words_a44.map(|word| i32::from_ne_bytes(word.to_ne_bytes()));
        world.variables[usize::from(slot)] = words;
        restore_player_records(world, slot, &player.player).map_err(|_| refused())?;
        let statistics = &mut world.player_state_mut(slot).statistics;
        for (id, row) in (0u8..).zip(rows.iter()) {
            statistics.restore_row(id, row.word, row.pairs.iter());
        }
        restored += rows.count();
    }
    assert!(restored as usize <= STATISTIC_COUNT * crate::world::PLAYER_COUNT_MAX);
    assert!(world.recording.loading, "under the loading flag");
    Ok(())
}

/// How many of each player's units hold a place on a resource in the file
/// ([`World::saved_place`]): what a replaced computer player's units give up as they are killed
/// (`crate::seated` step 3). The units take their places themselves only later
/// (`World::restore_state`).
fn saved_places(
    world: &World<'_>,
    players_chunk: &[u8],
) -> Result<[u32; crate::world::PLAYER_COUNT_MAX], scenario::Error> {
    let mut places = [0u32; crate::world::PLAYER_COUNT_MAX];
    let read = scenario::players_fields::read(players_chunk)?;
    for player in read.players.iter() {
        for unit in player.player.roster.buckets.iter().flat_map(|bucket| bucket.iter()) {
            if unit.complex_unit.and_then(|u| world.saved_place(u.state.word_1f8)).is_none() {
                continue;
            }
            if let Some(holder) = world.unit(unit.rts.unit_id).filter(|unit| unit.alive) {
                places[usize::from(holder.owner)] += 1;
            }
        }
    }
    assert!(world.recording.loading, "before the units take them");
    assert!(places.iter().sum::<u32>() <= world.unit_count, "one place a unit");
    Ok(places)
}

/// A file's player record the port refuses.
fn refused() -> LoadError {
    LoadError::Players(scenario::Error::Malformed)
}

/// Each player's unit-class upgrade levels (`EEPlayer::Load` steps 2 and 3, `FUN_00627452`;
/// `crate::player_records`).
fn restore_upgrades(world: &mut World<'_>, players_chunk: &[u8]) -> Result<(), LoadError> {
    let chunk = scenario::players_fields::read(players_chunk).map_err(LoadError::Players)?;
    let mut applied = 0u64;
    for (slot, player) in (0u8..).zip(chunk.players.iter()) {
        if world.player(slot).is_none() {
            continue;
        }
        for upgrade in player.player.upgrades.upgrades.iter() {
            let Ok(class) = u16::try_from(upgrade.class_id) else { continue };
            let levels = world.restore_upgrade_levels(slot, class, &upgrade.levels);
            applied += u64::from(levels.map_err(|_| refused())?);
        }
    }
    let levels = u64::try_from(crate::player_records::LEVEL_MAX).expect("positive");
    let classes = u64::try_from(world.rules.classes.len()).expect("bounded");
    let players = u64::try_from(crate::world::PLAYER_COUNT_MAX).expect("small");
    assert!(applied <= players * classes * 16 * levels, "bounded levels a stat");
    assert!(world.recording.loading, "under the loading flag");
    Ok(())
}

/// Each player's next serial as the file keeps it (`RTSPlayer::Load` 0055fc01, step 4's
/// `+0x458`), past its units and those made and deleted before the save (`notes/players.md`
/// 16). The start's town points take their serials from there, as the first tick's drain gives
/// them **[sure]**: player 2 of the basics has units to 0x0200001e, four empty entries where
/// older points were and a next serial of 200, and the original's dumps have the new points at
/// 0x020000c8 to cb (`notes/parity.md` 9). The port gives them as the file loads, a tick early
/// **[port]**, so a file written back at tick 0 has its serials past them.
fn restore_serials(world: &mut World<'_>, players_chunk: &[u8]) -> Result<(), LoadError> {
    let chunk = scenario::players_fields::read(players_chunk).map_err(LoadError::Players)?;
    let mut restored = 0u32;
    for (slot, player) in (0u8..).zip(chunk.players.iter()) {
        if world.player(slot).is_none() {
            continue;
        }
        let next = player.player.roster.next_serial;
        world.restore_next_serial(slot, next).map_err(|_| refused())?;
        restored += 1;
    }
    assert!(restored as usize <= crate::world::PLAYER_COUNT_MAX, "a serial a player");
    assert!(!world.recording.loading, "after the load's flag is down");
    Ok(())
}

/// The rest of a player's record the port keeps (`crate::player_records`): its upgrade queue
/// (step 18), whether it is out and its result (steps 4 and 22), whether it sees the whole map
/// (step 4's `+0x465`) and its tribute records (step 21).
fn restore_player_records(
    world: &mut World<'_>,
    slot: u8,
    player: &scenario::players_fields::PlayerBody<'_>,
) -> Result<(), crate::player_records::Refused> {
    for queued in player.improvements.iter() {
        world.restore_upgrade_queue(slot, queued.key, queued.value, queued.items.iter())?;
    }
    world.restore_result(slot, player.roster.flag_467 != 0, player.word_a30)?;
    // `+0x465`, the whole map visible (`EEMMakeWorldVisible`, trigger player kinds 9 and 10).
    world.set_sees_all(slot, player.roster.flag_465 != 0);
    // `+0x466`, the player's sight (`RTSPlayer::Load` 0055fc01): off, it sees all.
    world.set_sight(slot, player.roster.flag_466 != 0);
    let table = player.table;
    world.restore_tributes(slot, (table.rows, table.columns), table.cells.iter())?;
    // Step 24: the elevation bonus (`+0xa3c`) and the healing countdown (`+0xa40`).
    world.restore_step_24(slot, player.floats);
    // Step 24's `+0xb47`: whether it bought its civilization in play.
    world.civilizations.restore_bought(slot, player.bytes[3] != 0);
    // Step 23: its attack events, the shown ones seen again (`crate::player_events`).
    world.restore_events(slot, player.events.iter());
    // Step 19: its repair sites (`crate::repair_sites`).
    world.restore_repair_sites(slot, player.list_19.iter());
    // Steps 13 and 16: the selected and the saved groups' formations.
    let selected = (player.selected_word, player.selected_tail);
    let saved = core::array::from_fn(|at| player.saved_groups[at].word);
    world.restore_group_formations(slot, selected, &saved);
    // Their units (`crate::saved_selections`).
    world.restore_selection(slot, player.selected_units.iter())?;
    for (group, saved) in (0u8..).zip(&player.saved_groups) {
        world.restore_saved_group(slot, group, saved.units.iter())?;
    }
    assert!(world.player(slot).is_some(), "a player in the game");
    assert!(world.result_of(slot) <= 2, "none, victory or defeat");
    Ok(())
}

/// The map points of `player`'s events as the file lists them (`EEPlayer::Load` step 23,
/// `FUN_0055f047` → `EEPPlayerEvent::virtual_1` 0055e9ee: `+4` and `+8`, the newest first),
/// which the person's interface walks with Space; an event without a point holds -10000.
/// `None` when the chunk does not read or has no such player.
pub fn player_events(players_chunk: &[u8], player: u8) -> Option<impl Iterator<Item = (i32, i32)>> {
    let chunk = scenario::players_fields::read(players_chunk).ok()?;
    let found = chunk.players.iter().nth(usize::from(player))?;
    let events = found.player.events;
    assert!(usize::from(player) < crate::world::PLAYER_COUNT_MAX, "a player slot");
    Some(events.iter().map(|event| (event.words[0], event.words[1])))
}

/// Kills the units the file strands, as the game does once every unit is loaded and every
/// player set up (`notes/players.md` 9.5): `EEComplexUnit::ResolveReferences` (005e6024) hands
/// a unit to `EEPlayer::AddStrandedUnit` (00554e1c) when its holder (`+0x1d8`) exists but has no
/// transport room (class `+0x54c` below 1) or does not list it among its occupants
/// (`FUN_0044e4e0`), or when its reference `+0x1e0` names a unit the file lacks; then
/// `EEPlayer::KillStrandedUnits` (00557585) kills each player's, last added first, without a
/// body or a statistic (unit slot 0x60 with no flags), and queues it for delete. Returns how
/// many died.
fn kill_stranded(world: &mut World<'_>, chunk: &[u8]) -> Result<u32, LoadError> {
    use scenario::players::{Links, occupies};
    // (unit, holder or -1, flags), in file order: `DOOMED` when it is stranded whatever its
    // holder lists, `LISTED` once its holder is seen to list it.
    const DOOMED: u8 = 1;
    const LISTED: u8 = 2;
    #[allow(clippy::large_stack_arrays, reason = "made as a game loads, not in play")]
    let mut held = [(0u32, u32::MAX, 0u8); HELD_MAX];
    let mut count = 0usize;
    let mut full = false;
    scenario::players::read(chunk, &mut |_| {}, &mut |unit| {
        let links = unit.links;
        let named = |id: u32| Links::names(id).then(|| world.unit(id)).flatten();
        let lost = Links::refers(links.reference) && named(links.reference).is_none();
        // A holder that is no complex unit is none (005e6024's cast).
        let complex =
            |u: &&crate::units::Unit| crate::units::is_complex(world.class_of(u), u.class);
        let holder = named(links.holder).filter(complex);
        let holder = holder.map(|h| (h.id, world.class_of(h).transport_capacity));
        if world.unit(unit.unit_id).is_none() || !(lost || holder.is_some()) {
            return;
        }
        let Some(slot) = held.get_mut(count) else {
            full = true;
            return;
        };
        let doomed = lost || holder.is_some_and(|(_, room)| room < 1);
        let id = holder.map_or(u32::MAX, |(id, _)| id);
        *slot = (unit.unit_id, id, if doomed { DOOMED } else { 0 });
        count += 1;
    })
    .map_err(LoadError::Players)?;
    if full {
        return Err(LoadError::TooManyHeld);
    }
    // Whether each holder lists its occupant, read from the holder's own record.
    scenario::players::read(chunk, &mut |_| {}, &mut |holder| {
        for entry in held[..count].iter_mut().filter(|e| e.1 == holder.unit_id) {
            if occupies(chunk, &holder, entry.0) {
                entry.2 |= LISTED;
            }
        }
    })
    .map_err(LoadError::Players)?;
    let (mut killed, mut on_cliffs) = (0u32, 0u32);
    let players = u32::try_from(crate::world::PLAYER_COUNT_MAX).expect("a few players");
    let with_ai = crate::computer_restart::players_with_ai(chunk);
    for player in 0..players {
        // The computer player's own, added last by its post-load pass (0043d8ed), die first.
        let slot = u8::try_from(player).expect("a player slot");
        let seated = world.seated >> player & 1 == 1;
        if with_ai[usize::from(slot)] && !seated && !world.cliff_strandings_off {
            on_cliffs += strand_on_cliffs(world, slot)?;
        }
        for entry in held[..count].iter().rev() {
            let stranded =
                entry.2 & DOOMED != 0 || (Links::names(entry.1) && entry.2 & LISTED == 0);
            let computer = with_ai[usize::from(slot)] && !seated;
            if stranded && entry.0 >> 24 == player && world.strand_loaded(entry.0, computer) {
                killed += 1;
            }
        }
    }
    assert!(killed as usize <= count, "each unit once");
    assert!(count <= HELD_MAX);
    Ok(killed + on_cliffs)
}

/// The projectiles a saved game holds at most: every shot in flight and every remains.
const PROJECTILES_MAX: usize = crate::shots::SHOTS_MAX + crate::remains::REMAINS_MAX;

/// The unit classes of projectiles (`class+0x620`): 9, 11, 12 and 20.
const PROJECTILE_CLASSES: [i32; 4] = [9, 11, 12, 20];

/// A computer player's units on cliffs (`EEComputerPlayer::Update` 0043d8ed, its last walk;
/// `notes/players.md` 9.5): walking `player`'s unit list (`+0x450`) from its head, each complex
/// unit on the map (`+0x1c` not -10000, its tile `+0x14`, the footprint's low corner) whose
/// tile is a cliff face (class 9) is stranded (`AddStrandedUnit` 00554e1c) unless it is a path
/// point (object 0xdf), its class flies or sails (`+0x5d4 & 5`), is a projectile's (`+0x620`) or
/// may enter cliffs (`+0x5df`, the class-9 entry of `+0x5d6`). `KillStrandedUnits` (00557585)
/// then kills the player's stranded units from the last added, and queues each for delete, a
/// body that lay on such a tile too. Returns how many died.
fn strand_on_cliffs(world: &mut World<'_>, player: u8) -> Result<u32, LoadError> {
    #[allow(clippy::large_stack_arrays, reason = "made as a game loads, not in play")]
    let mut found = [0u32; HELD_MAX];
    let mut count = 0usize;
    for index in world.owner_list(player) {
        let unit = &world.units()[crate::map::index(index)];
        // A body is asked like the living: nothing here reads the hit points.
        let there = unit.alive || unit.corpse > 0;
        if !there || unit.held || unit.container != 0 || unit.off_map.is_some() {
            continue;
        }
        let class = world.class_of(unit);
        let flies_or_sails = crate::animation::AIR_CLASSES.contains(&class.unit_class)
            || crate::collision::on_water(class.unit_class);
        let spared = unit.class == crate::units::ALWAYS_COMPLEX
            || !crate::units::is_complex(class, unit.class)
            || flies_or_sails
            || PROJECTILE_CLASSES.contains(&class.unit_class)
            || class.passes[usize::from(rts_engine::map::TILE_CLASS_CLIFF)];
        if spared {
            continue;
        }
        let (x, y) = unit.corner(class.tile_size.clamp(1, 16));
        if world.map().tile(x, y).is_some_and(|t| t.class == rts_engine::map::TILE_CLASS_CLIFF) {
            let Some(slot) = found.get_mut(count) else { return Err(LoadError::TooManyHeld) };
            *slot = unit.id;
            count += 1;
        }
    }
    let mut killed = 0u32;
    for id in found[..count].iter().rev() {
        killed += u32::from(world.strand_loaded(*id, true));
    }
    assert!(killed as usize <= count, "each unit once");
    assert!(count <= HELD_MAX, "bounded");
    Ok(killed)
}

/// Gives a loaded unit the port's order for its saved goal (`scenario::players::Goal`); returns
/// whether there was one. Only the goal the unit pursues comes back here, as the order that
/// would have made it. The goals queued after it (the original's queue, 004412d4) and the goal's
/// progress (a gatherer's load, an explorer's window) come back from the unit's record, in
/// `crate::restore`, `crate::restore_goals` and `crate::restore_state`.
fn resume_goal(world: &mut World<'_>, saved: &SavedUnit, goal: scenario::players::Goal) -> bool {
    use crate::command::Action;
    use scenario::players::Goal;
    let unit = saved.unit_id;
    let Some(owner) = u8::try_from(saved.owner).ok().filter(|o| world.player(*o).is_some()) else {
        return false;
    };
    let Some(found) = world.unit(unit).filter(|u| u.alive) else { return false };
    // A scripted unit orders nothing, in a scenario or a saved game: it goes on from its record
    // (`crate::restore_state`), as every unit does in the original (005e191d, 005e6024). An order
    // is left for a unit with no script **[port]**, which the game's own data has none of.
    // One held off the map takes none either, in any file: its goal and action come back from
    // its record as they are (`crate::restore`, 005e191d). An order would reach it
    // (`World::reached`), and give a passenger a group and an attack entered anew.
    if world.resumes(found) || found.held {
        return true;
    }
    // A target is named by id, -1 for none; one the world lacks (dead, or refused) is no order.
    let living = |id: u32| world.unit(id).is_some_and(|u| u.alive).then_some(id);
    let tile = |point: [f32; 3]| tile_at(world, point[0], point[1]);
    let action = match goal {
        Goal::Location { point } => tile(point).map(|goal| Action::Move { unit, goal }),
        Goal::AttackUnit { target, .. } => {
            living(target).map(|target| Action::Attack { unit, target })
        }
        Goal::AttackGround { point } => tile(point).map(|tile| Action::AttackGround { unit, tile }),
        Goal::BuildRepair { target } => {
            living(target).map(|target| Action::Construct { unit, target })
        }
        Goal::Gather { target, .. } => living(target).map(|target| Action::Gather { unit, target }),
        // A transport's own load goal names itself: it waits for units to board, which the
        // port's Load order (a unit boarding a transport) does not say. Real saves hold them.
        Goal::LoadTransport { container, .. } => living(container)
            .filter(|transport| *transport != unit)
            .map(|transport| Action::Load { unit, transport }),
        Goal::LoadGarrison { container, .. } => {
            living(container).map(|container| Action::Garrison { unit, container })
        }
        Goal::UnloadTransport { tile: (x, y), .. } => {
            #[allow(clippy::cast_precision_loss, reason = "tiles are far below 2^24")]
            let at = tile_at(world, x as f32 + 0.5, y as f32 + 0.5);
            at.map(|(x, y)| Action::Unload { transport: unit, x, y })
        }
        Goal::Explore { .. } => Some(Action::Explore { unit }),
        Goal::HealUnit { target } => {
            target.and_then(living).map(|target| Action::Heal { unit, target })
        }
        Goal::Patrol { .. } | Goal::CastCalamity { .. } => None,
    };
    let Some(action) = action else { return false };
    assert_eq!(action.ordered_unit(), Some(unit), "an order for the unit itself");
    world.resume_order(owner, action);
    assert!(world.unit(unit).is_some(), "the unit is still the world's");
    true
}

/// The tile holding a point given in tiles, when it is on the map.
fn tile_at(world: &World<'_>, x: f32, y: f32) -> Option<(u16, u16)> {
    let size = world.map().side();
    if !(x.is_finite() && y.is_finite() && x >= 0.0 && y >= 0.0) {
        return None;
    }
    #[allow(clippy::cast_precision_loss, reason = "a map's side is far below 2^24")]
    let side = size as f32;
    if x >= side || y >= side {
        return None;
    }
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "checked above")]
    let tile = (x as u16, y as u16);
    assert!(u32::from(tile.0) < size && u32::from(tile.1) < size, "on the map");
    Some(tile)
}

/// Places one saved unit with its id and health: on its tile's centre, or held when the file
/// keeps it off the map. Returns whether it is held, or `None` when the world refuses it.
fn spawn(world: &mut World<'_>, unit: &SavedUnit, scenario_file: bool) -> Option<bool> {
    let owner = u8::try_from(unit.owner).ok()?;
    let class = u16::try_from(unit.class_id).ok()?;
    let of = world.class(class).filter(|c| c.present)?;
    // An entry of the other sort than its class makes no unit (`EEPlayer::RestoreUnit` 00558cdd
    // reads it into one of its own, which it drops).
    if crate::units::is_complex(of, class) != unit.complex {
        return None;
    }
    world.player(owner)?;
    // `EEUnit::Save` writes the hit points over the maximum of the owner's own copy of the
    // class (`+0x34`'s `+0x144`), with the upgrades `restore_upgrades` has put back. A ratio of
    // exactly 0, a unit saved as it died, is placed with 1 and laid dead below.
    let full = world.kind(owner, class).hit_points;
    // A unit may have more than the maximum, a ratio above 1, which the load gives back.
    let ratio = if unit.hit_points.is_finite() { unit.hit_points.max(0.0) } else { 1.0 };
    let health = crate::conversion::loaded_hit_points(full, ratio).max(1);
    // Saved at none: a body, or a felled tree (`crate::restore_state`). One off the map is no
    // less dead: whoever died aboard or in a garrison stays in Dying there, in its player's list
    // for good (`ConvertLoadedRatios` 00616e4d gives it 0 back; NeoEE has 29 of one player's in a
    // late game of the user's).
    // A building at 0 or below stands (`Unit::spent`) unless its action says that it fell. The
    // action does say it: `EEComplexUnit::Restore` (005e191d) gives back the record's whatever
    // the hit points, a unit enters the death family only by its `Kill` (`SetAction` 6000 or
    // 6003 in 005ed43f, all of it under hit points other than 0), which empties them for good,
    // and `SetHitPoints_00616f30`, which leaves a building at 0, enters no action. So a gate at
    // 0 in Dying was killed, and one in an action of its doors was left so. Only
    // a site, a gate or a unit made a copy (`crate::unit_copy`), a building or not, is left at
    // exactly 0; any other at 0 is a map's scenery, a body in Idle
    // (`World::restore_body`).
    let action = unit.action.and_then(|action| u16::try_from(action).ok());
    let fell = action.is_none_or(|a| crate::death::in_family(a) || crate::death::collapses_in(a));
    let gate = of.unit_class == crate::behavior::gates::GATE_CLASS;
    let left =
        unit.hit_points < 0.0 || unit.hit_points == 0.0 && (gate || unit.finished == Some(false));
    let copied = unit.copied && unit.hit_points == 0.0;
    let left = crate::units::is_building(of) && left || copied;
    let spent = left && !fell && full > 0;
    let gone = ratio == 0.0 && full > 0 && !spent;
    let held = unit.tile_x == OFF_MAP || unit.tile_y == OFF_MAP;
    let placed = if held {
        world.spawn_held(owner, class, Some(health), unit.unit_id)
    } else {
        #[allow(clippy::cast_precision_loss, reason = "tiles are far below 2^24")]
        let centre = {
            // The saved tile is the lowest of the footprint, a plain unit's too: it is all that
            // `CreateUnitAtTile` (0061ed60) gives one (`crate::debris`).
            let half = world.class(class).map_or(1, |c| c.tile_size.clamp(1, 16)) as f32 * 0.5;
            (unit.tile_x as f32 + half, unit.tile_y as f32 + half)
        };
        // A site whose construction byte (`+0x340`) is clear is still being built.
        let finished = unit.finished != Some(false);
        let mut place = |at| {
            let tile = (unit.tile_x, unit.tile_y);
            let filed = crate::units::Filed { id: unit.unit_id, finished, tile };
            world.spawn_filed(owner, class, at, Some(health), filed)
        };
        // Where the unit stands, or its footprint's centre when that is not on the map.
        let exact = standing_at(unit).and_then(|at| place(at).ok());
        exact.map_or_else(|| place(centre), Ok)
    };
    let id = placed.ok()?;
    // Spawning holds a restored unit to its class's own maximum.
    let index = world.index_of(id)?;
    world.units[crate::map::index(index)].hit_points = health;
    if spent {
        // It has laid the sight of one with hit points: with none, it sees its footprint. The
        // ratio is converted again by the final maximum (`World::convert_loaded_ratios`).
        world.sight(index, false);
        let below = crate::conversion::loaded_health(full, unit.hit_points);
        world.unit_mut(index).copied = unit.copied;
        world.unit_mut(index).set_health(below);
        world.sight(index, true);
    }
    if let Some(yaw) = unit.transform.and_then(|m| facing(&m)) {
        world.face(id, yaw);
    }
    // The height with the rest of the transformation, which need not be its ground's.
    if let Some(transform) = unit.transform {
        world.restore_height(id, transform[11]);
    }
    // A building's record may keep the tile of its middle (`Unit::tile_on_middle`).
    let stands = world.units[crate::map::index(index)].tile();
    let kept = (u32::try_from(unit.tile_x).ok(), u32::try_from(unit.tile_y).ok());
    if !held && kept == (Some(stands.0), Some(stands.1)) {
        world.tile_on_middle(index);
    }
    // The animation as the record left it (`EEComplexUnit::Restore` 005e191d).
    if let Some(saved) = unit.animation {
        world.restore_animation(id, &saved, scenario_file);
    }
    // The mana as a ratio of the maximum, with its countdown (`ConvertLoadedRatios` 005e5e7a).
    if let Some((ratio, countdown)) = unit.mana {
        world.restore_mana(id, ratio, countdown);
    }
    // The morale counters the batteries and the cries hold (`crate::calamity_restore`).
    if let Some(counters) = unit.morale {
        world.restore_morale(id, counters);
    }
    restore_resource(world, id, unit);
    if gone {
        world.lay_loaded_dead(id);
    }
    assert_eq!(id, unit.unit_id, "the file's id");
    assert!(world.unit(id).is_some_and(|u| u.hit_points <= health && u.held == held));
    Some(held)
}

/// The `EEUnit` resource fields as the record left them (`EEUnit::Restore` 00616dd5 reads
/// `+0x38` and `+0x40` straight back; `ConvertLoadedRatios` 00616e4d touches only the hit
/// points): a resource's amount left, or a gatherer's load and its type. The port keeps the
/// two apart, `Unit::load` and `Unit::load_type` for a class that carries (a carry capacity)
/// and `Unit::amount` for the rest, as its gather does. A carrier keeps its type with an empty
/// load too, as `+0x38` outlives the drop-off (the port's gather never clears `load_type`
/// either). A load of a type that is not a stockpile's (2 to 6) is left empty **[port: the
/// original keeps any word]**.
fn restore_resource(world: &mut World<'_>, id: u32, saved: &SavedUnit) {
    let Some(index) = world.index_of(id) else { return };
    let found = world.units[crate::map::index(index)];
    let resource = world.class_of(&found).carry_capacity <= 0.0;
    let amount = u32::try_from(saved.amount).unwrap_or(0);
    let kind = u8::try_from(saved.resource_type).ok().filter(|k| (2..=6).contains(k));
    if resource {
        world.units[crate::map::index(index)].amount = amount;
        // The type a trigger gave it before the save; the one it was made with is not kept.
        if let Some(kind) = kind {
            world.give_resource_type(index, kind);
        }
    } else if let Some(kind) = kind {
        let unit = &mut world.units[crate::map::index(index)];
        (unit.load, unit.load_type) = (amount, kind);
    }
    let unit = &world.units[crate::map::index(index)];
    assert_eq!(unit.id, id, "the unit asked for");
    assert!(!resource || unit.amount == amount, "a resource keeps what it had left");
}

/// Where a complex unit stands: its transformation's translation (slots 3 and 7, in tiles),
/// which `EEComplexUnit::Restore` hands to the physical model's `SetLocation` with the rest of
/// the transformation (`notes/saved-games-format.md` 5). It is the centre of the unit's
/// footprint, the saved tile being the footprint's lowest tile. A plain unit keeps only its
/// tile; `None` then, or when the translation is not a place.
pub fn standing_at(unit: &SavedUnit) -> Option<(f32, f32)> {
    let transform = unit.transform?;
    let (x, y) = (transform[3], transform[7]);
    if !(x.is_finite() && y.is_finite() && x >= 0.0 && y >= 0.0) {
        return None;
    }
    assert!(unit.complex, "only complex units keep a transformation");
    assert!(x >= 0.0 && y >= 0.0, "a place on the map's side of the origin");
    Some((x, y))
}

/// The yaw a saved transformation faces (0 toward +y, positive toward −x): where it sends +y,
/// its second column; `None` when that has no direction in the plane.
pub fn facing(transform: &[f32; 16]) -> Option<f32> {
    let (forward_x, forward_y) = (transform[1], transform[5]);
    if !(forward_x.is_finite() && forward_y.is_finite()) || (forward_x == 0.0 && forward_y == 0.0) {
        return None;
    }
    let yaw = crate::scalar::atan2(-forward_x, forward_y);
    assert!(yaw.is_finite(), "a direction");
    assert!(yaw.abs() <= core::f32::consts::PI + 1.0e-4, "within a turn");
    Some(yaw)
}

/// Gives one player its shared sight and its stances, as its record holds them. Every player's
/// come before the units are placed: `EEPPlayerHelper::Restore` (0053efc5) lists who shares whose
/// sight as the file is read, and the units lay theirs in `CreatePlayers_0052f327`, later. A
/// wonder is counted for every player and each one's allies of that moment (`crate::sight`).
fn restore_alliances(world: &mut World<'_>, player: &scenario::players::Player<'_>) {
    let Some(slot) = u8::try_from(player.index).ok().filter(|p| world.player(*p).is_some()) else {
        return;
    };
    assert_eq!(world.units().len(), 0, "nobody sees yet");
    world.set_shared_sight(slot, player.shared_sight);
    let players = usize::from(world.player_count());
    for (other, stance) in (0u8..).zip(player.diplomacy).take(players) {
        world.set_war(slot, other, stance == 1);
    }
    assert!(!world.at_war(slot, slot), "nobody is at war with itself");
}

/// Starts one player as its record holds it; returns the researched techs granted.
fn start_player(world: &mut World<'_>, player: &scenario::players::Player<'_>) -> u32 {
    let Some(slot) = u8::try_from(player.index).ok().filter(|p| world.player(*p).is_some()) else {
        return 0;
    };
    // A computer player's Active toggle (`+0xef9`) is the file's: the scheduler passes over a
    // player whose toggle is off (`ThinkNextComputerPlayer_0042f395`).
    if let Some(computer) = player.computer {
        world.set_ai_toggle(slot, crate::world::AI_ACTIVE, computer.active != 0);
        // Its saved favorites, which the start's picks replace only where a class passes.
        let favorites = [computer.land_favorite, computer.sea_favorite, computer.air_favorite];
        world.load_favorites(slot, favorites);
    }
    world.set_stockpile(slot, player.stockpile);
    let epoch_of = |e: Option<u32>| {
        e.and_then(|e| u8::try_from(e).ok()).filter(|e| *e < crate::techs::EPOCH_COUNT)
    };
    let current = epoch_of(player.epoch);
    if let Some(epoch) = current {
        world.set_epoch(slot, epoch);
    }
    // `EETechTree::SetUpAtGameStart` (005bc173), in its order: the disabled list, the starting
    // epochs replayed, the obsolete and researched lists, then the stored counters.
    let states = player.tech_states().take(crate::techs::TECH_COUNT_MAX);
    world.apply_disabled_techs(slot, states.filter(|t| t.disabled).map(|t| t.id));
    let tree = player.tree.unwrap_or_default();
    let highest = epoch_of(Some(tree.highest_epoch)).unwrap_or(crate::techs::EPOCH_COUNT - 1);
    if let Some(starting) = epoch_of(player.starting_epoch) {
        world.start_epochs(slot, starting, highest);
    }
    let states = player.tech_states().take(crate::techs::TECH_COUNT_MAX);
    world.apply_obsolete_techs(slot, states.filter(|t| t.obsolete).map(|t| t.id));
    // The loader puts the epochs 0 to the current one before the stored techs (005bc1f2).
    for epoch in 0..=current.unwrap_or(0) {
        world.research_epoch(slot, epoch);
    }
    let granted = grant_researched(world, slot, player);
    if let Some(tree) = player.tree {
        world.set_wonder_gap(slot, tree.wonder_gap);
        world.restore_advance_counters(slot, &tree.advance_counters);
    }
    // `CreatePlayers_0052f327`'s references, after the tree's start (`crate::media_references`).
    world.reference_citizens(slot);
    assert!(world.player(slot).is_some(), "a player in the game");
    assert!(granted as usize <= crate::techs::TECH_COUNT_MAX, "a tech once at most");
    granted
}

/// Grants a player's researched techs in file order (`FUN_005bb8c5`) through node slot 6
/// (`World::mark_researched`, 005bf335): epochs are researched already; a disabled tech, one
/// of kind 3 or 5, or one outside ids 1000..15000 is left alone, and nothing counts toward
/// the next epoch.
fn grant_researched(
    world: &mut World<'_>,
    slot: u8,
    player: &scenario::players::Player<'_>,
) -> u32 {
    let mut granted = 0u32;
    for state in player.tech_states().take(crate::techs::TECH_COUNT_MAX) {
        let Ok(at) = world.techs().binary_search_by_key(&state.id, |t| t.id) else { continue };
        if !state.researched {
            continue;
        }
        let position = u16::try_from(at).expect("under TECH_COUNT_MAX");
        // `+6` first, then node slot 6.
        world.mark_tech_node_available(slot, position);
        granted += u32::from(world.mark_researched(slot, position));
    }
    assert!(granted as usize <= world.techs().len(), "each tech once at most");
    assert!(world.player(slot).is_some());
    granted
}

/// The world chunk's settings, which a saved game's loader puts over the header's options
/// (`FUN_0053fe1f`): the population limit, the wonders needed, whether victory is allowed, the
/// time of day, the speed, the teams, the game flags and the town and herd counters. The zoom
/// goes to the camera (the record's `+0x4d4`, which no game code reads) and the water byte to
/// the record's `+0x4fa`, which nothing reads either.
fn apply_settings(world: &mut World<'_>, settings: &Settings<'_>) {
    // Whatever the file holds: the chunk's limit goes to the record's `+0x3f8` (0053fe1f) and on
    // to the world's slot 8 (0053ba3c) unchecked, and NeoEE's lobby gives limits past the
    // base game's 1200 (the user's saves hold 1500 to 4000). Only a limit no lobby gives is held.
    let limit = settings.population_limit.min(POPULATION_LIMIT_HELD);
    world.set_population_limit(limit);
    let wonders = u8::try_from(settings.wonders_needed).unwrap_or(u8::MAX);
    world.set_wonders_needed(wonders);
    world.set_conquest(settings.victory_allowed);
    // The time of day (`FUN_0052e7c8` puts the record's `+0x4d8` back through `FUN_00531292`).
    world.set_sun(settings.time_of_day);
    // The file's game speed, whatever the lobby said (`EEPWorldHelper::CopyToGameState`
    // 0053fe1f, then `EEWorld::SetUpGame` and the speed's listener): the Learning Campaign's
    // scenarios carry 1.5. A speed no game sets (zero divides) leaves the world's own.
    let speeds = crate::time::SPEED_MIN..=crate::time::SPEED_MAX;
    if speeds.contains(&settings.game_speed) {
        world.set_speed(settings.game_speed);
    }
    // The last herd id given, which herds formed from now on count on from (`CopyToGameState`
    // puts `+0x34` in the record's `+0x4f8`, which `EEWorld::SetUpGame_0052e7c8` copies to the
    // world's `+0xb68`, before the start forms the file's herds).
    world.herds.last_id = settings.herd_counter;
    // The flags and the town counter, by the same copies (`crate::world_options`).
    world.set_options(crate::world_options::WorldOptions {
        unit_improvements: settings.unit_improvements,
        teams_locked: settings.teams_locked,
        cheats_allowed: settings.cheats_allowed,
        // Set before the towns were rebuilt, which counted it on (`load_file`).
        town_counter: world.options().town_counter,
    });
    // A file's teams stand as listed (`EEWorld::SetUpGame_0052e7c8`); a file with none forms
    // them from the stances before the first tick (`crate::teams`) **[likely: the world
    // chunk's teams are the game-state record's]**.
    if settings.team_count > 0 {
        world.load_teams(&mut |push| {
            for at in 0..settings.team_count {
                let mut team = crate::teams::Team::EMPTY;
                let slots = u32::try_from(crate::world::PLAYER_COUNT_MAX).expect("small");
                let _ = settings.team(at, &mut |member| {
                    if member < slots {
                        team.add(u8::try_from(member).expect("a slot"));
                    }
                });
                push(team);
            }
        });
    }
    assert!(limit <= POPULATION_LIMIT_HELD, "a limit the world takes");
    assert_eq!(world.population_limit, limit, "the file's own limit");
}

/// The most a damaged file's population limit counts for, `World::set_population_limit`'s own.
const POPULATION_LIMIT_HELD: u32 = 100_000;

/// What [`save_players`] wrote.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Saved {
    /// The new players chunk's length.
    pub length: u32,
    /// Unit entries placed and healed from the world, and entries emptied for dead units.
    pub updated: u32,
    pub removed: u32,
    /// Units play made, added as entries of their own (`crate::save_fresh`).
    pub added: u32,
    /// Units the chunk could not take: it has no such player.
    pub unwritten: u32,
}

/// Writes the world's players and units over `chunk`, the unpacked players chunk of the file
/// the world was loaded from (`game::original::load`), into `out`, with `scratch` as large as
/// `out` (`scenario::rewrite`): each unit entry the world knows placed and healed or, dead,
/// emptied; the units the chunk lacks added; each player's tally, stockpile, stances,
/// epochs, researched techs and serial counter set. Everything the reader does not report is kept as
/// the file had it (`notes/saved-games-format.md` 5).
pub fn save_players(
    world: &World<'_>,
    chunk: &[u8],
    scratch: &mut [u8],
    out: &mut [u8],
) -> Result<Saved, scenario::Error> {
    scenario::players::read(chunk, &mut |_| {}, &mut |_| {})?;
    let mut length = chunk.len();
    scratch.get_mut(..length).ok_or(scenario::Error::OutputSmall)?.copy_from_slice(chunk);
    let mut saved = Saved::default();
    (saved.added, saved.unwritten) = add_new_units(world, (scratch, &mut length), out)?;
    for slot in 0..world.player_count() {
        if world.player(slot).is_some() {
            update_player(world, slot, &mut scratch[..length])?;
        }
    }
    let mut hint = 0u32;
    let mut kept = 0u32;
    let rewrite = &mut |unit: &SavedUnit| {
        let wanted = rewrite_of(world, unit, &mut hint);
        kept += u32::from(wanted == scenario::rewrite::Rewrite::Keep);
        wanted
    };
    let rewritten = scenario::rewrite::rewrite_units(&scratch[..length], out, rewrite)?;
    (saved.updated, saved.removed) = (rewritten.updated, rewritten.removed);
    // Then each complex unit's record: its goals, its path, its timers (`crate::save_record`).
    length = crate::map::index(rewritten.length);
    scratch.get_mut(..length).ok_or(scenario::Error::OutputSmall)?.copy_from_slice(&out[..length]);
    // Each record's lists are made in the room behind the chunk.
    let (chunk, room) = scratch.split_at_mut(length);
    length = crate::map::index(save_records(world, (chunk, room), out)?);
    // Then each player's own records, their lists made in the room behind the chunk
    // (`crate::save_player`).
    scratch.get_mut(..length).ok_or(scenario::Error::OutputSmall)?.copy_from_slice(&out[..length]);
    let (chunk, room) = scratch.split_at_mut(length);
    saved.length = world.save_player_records(chunk, room, out)?;
    // A projectile in the air or lying has no unit to place, so its entry is kept as
    // `save_records` writes it: on a file with no units of its own, as a random map's, those
    // are the entries that units alone do not account for.
    let entries = saved.updated + saved.removed + kept;
    assert!(entries >= saved.added, "every added unit has its entry");
    assert!(crate::map::index(saved.length) <= out.len(), "inside the output");
    assert!(saved.length > 0, "a players chunk has its header at least");
    Ok(saved)
}

/// Writes `chunk` into `out` with every complex unit's record as the world holds it
/// (`World::save_record`, which makes one's lists at a time in `room`); returns the new length.
fn save_records(
    world: &World<'_>,
    (chunk, room): (&[u8], &mut [u8]),
    out: &mut [u8],
) -> Result<u32, scenario::Error> {
    let read = scenario::players_fields::read(chunk)?;
    // Each player's groups, read once: a player is found only by reading every record of those
    // before it, its units' too, which once a unit made a save of 12,000 units take seconds.
    let mut groups = [None; crate::world::PLAYER_COUNT_MAX];
    for (slot, player) in groups.iter_mut().zip(read.players.iter()) {
        *slot = Some(player.player.groups);
    }
    let mut hint = 0u32;
    let mut written = 0u32;
    let length = scenario::rewrite::rewrite_records(chunk, out, &mut |entry, emit| {
        let Some(index) = find(world, entry.rts.unit_id, &mut hint) else {
            // A projectile's record, written whole from the world (`crate::shot_entries`).
            world.with_projectile_entry(entry.rts.unit_id, emit)?;
            return Ok(());
        };
        let owner = crate::map::index(entry.rts.unit_id >> 24);
        let Some(groups) = groups.get(owner).and_then(Option::as_ref) else { return Ok(()) };
        written += 1;
        world.save_record(index, entry, (groups, &mut *room), emit)
    })?;
    assert!(written <= world.unit_count, "a record a unit");
    assert!(crate::map::index(length) <= out.len(), "inside the output");
    Ok(length)
}

/// Adds every unit the chunk in `scratch` (its first `length` bytes) does not hold, bodies
/// included, each as a fresh entry of its class (`World::fresh_entry`) under its own id, using
/// `out` as working space; returns the units added and those that could not be, whose player
/// the chunk does not have.
#[allow(clippy::large_stack_arrays, reason = "the new units' ids, made as a game saves")]
fn add_new_units(
    world: &World<'_>,
    (scratch, length): (&mut [u8], &mut usize),
    out: &mut [u8],
) -> Result<(u32, u32), scenario::Error> {
    const WORDS: usize = (crate::units::UNIT_COUNT_MAX / 64) as usize;
    let mut seen = [0u64; WORDS];
    let mut hint = 0u32;
    scenario::players::read(&scratch[..*length], &mut |_| {}, &mut |unit| {
        if let Some(index) = find(world, unit.unit_id, &mut hint) {
            seen[crate::map::index(index / 64)] |= 1 << (index % 64);
        }
    })?;
    // The projectiles the chunk holds, by id (`crate::shot_entries`).
    let mut projectiles = [0u32; PROJECTILES_MAX];
    let mut held_projectiles = 0usize;
    scenario::players::read(&scratch[..*length], &mut |_| {}, &mut |unit| {
        let projectile = crate::shot_entries::is_projectile(world, unit.class_id);
        if projectile {
            let held = &mut held_projectiles;
            crate::room::push("projectiles of a file", &mut projectiles, held, unit.unit_id);
        }
    })?;
    let projectiles = &mut projectiles[..held_projectiles];
    projectiles.sort_unstable();
    let mut ids = [0u32; crate::units::UNIT_COUNT_MAX as usize + PROJECTILES_MAX];
    let mut count = 0usize;
    for (index, unit) in (0u32..).zip(world.units()) {
        let held = seen[crate::map::index(index / 64)] >> (index % 64) & 1 == 1;
        if !held && !world.leaves_no_entry(unit) {
            (ids[count], count) = (unit.id, count + 1);
        }
    }
    for id in world.projectile_ids() {
        if projectiles.binary_search(&id).is_err() {
            crate::room::push("units a file leaves out", &mut ids, &mut count, id);
        }
    }
    if count == 0 {
        return Ok((0, 0));
    }
    let ids = &mut ids[..count];
    ids.sort_unstable_by_key(|id| scenario::players::bucket_order(*id));
    let fresh = |id: u32| {
        // A projectile's record is written whole by `save_records`.
        if let Some(projectile) = world.projectile_fresh(id) {
            return projectile;
        }
        let unit = world.unit(id).expect("a unit of the world");
        // A held unit goes on the grid's first tile until its entry is placed.
        let tile = if unit.held { (0, 0) } else { tile_of(world, unit, true) };
        (world.fresh_entry(unit), tile)
    };
    let (longer, added) = scenario::fresh::add_units_as(&scratch[..*length], ids, &fresh, out)?;
    *length = crate::map::index(longer);
    let room = scratch.get_mut(..*length).ok_or(scenario::Error::OutputSmall)?;
    room.copy_from_slice(&out[..*length]);
    let unwritten = u32::try_from(count).expect("under UNIT_COUNT_MAX") - added;
    let most = world.unit_count as usize + PROJECTILES_MAX;
    assert!((added + unwritten) as usize <= most, "each unit once");
    assert!(*length <= scratch.len(), "inside the scratch");
    Ok((added, unwritten))
}

/// The index of the unit with `id`, looked for first at `hint`: [`load`] places units in the
/// chunk's order, so walking the chunk again finds each where the last one was found, plus
/// one. `hint` moves past the unit found.
fn find(world: &World<'_>, id: u32, hint: &mut u32) -> Option<u32> {
    let units = world.units();
    let index = match units.get(crate::map::index(*hint)) {
        Some(unit) if unit.id == id => *hint,
        _ => world.index_of(id)?,
    };
    *hint = index + 1;
    assert_eq!(units[crate::map::index(index)].id, id, "the unit asked for");
    assert!(crate::map::index(*hint) <= units.len(), "a hint at most one past the end");
    Some(index)
}

/// Writes player `slot`'s state into the chunk.
fn update_player(world: &World<'_>, slot: u8, chunk: &mut [u8]) -> Result<(), scenario::Error> {
    let player = world.player(slot).expect("a player in the game");
    let mut stances = [None; scenario::players::DIPLOMACY_SLOTS as usize];
    for other in 0..world.player_count() {
        stances[usize::from(other)] = Some(u32::from(world.at_war(slot, other)));
    }
    let techs = world.techs();
    let researched = |id: i32| {
        let position = techs.binary_search_by_key(&id, |t| t.id).ok()?;
        let position = u16::try_from(position).ok()?;
        // Only a tech the world researched is set: the rest keep the file's flags.
        world.researched(slot, position).then_some(true)
    };
    let state = scenario::rewrite::PlayerState {
        stockpile: player.stockpile,
        stances,
        epochs: Some((u32::from(player.epoch), u32::from(world.starting_epoch(slot)))),
        next_serial: world.serials[usize::from(slot)],
        tally: world.gained_tally(slot),
    };
    assert!(state.stances.iter().flatten().all(|s| *s <= 1), "war or not");
    // A slot the chunk does not hold keeps nothing to write into.
    scenario::rewrite::update_player(chunk, u32::from(slot), &state, &researched)?;
    assert!(world.player_count() as usize <= stances.len(), "a stance per slot");
    assert_eq!(stances[usize::from(slot)], Some(0), "never at war with itself");
    Ok(())
}

/// Whether the world refuses `saved` as a file loads ([`spawn`]), so that it never had the unit:
/// one of a player or a class it lacks, of the other sort than its class, of a tile off its map,
/// or of a record past the players in use.
fn refuses(world: &World<'_>, saved: &SavedUnit) -> bool {
    if saved.owner >= u32::from(world.players_in_use()) {
        return true;
    }
    let player = u8::try_from(saved.owner).ok().filter(|p| world.player(*p).is_some());
    let number = u16::try_from(saved.class_id).ok();
    let class = number.and_then(|number| Some((number, world.class(number)?)));
    let side = i32::try_from(world.map().side()).expect("a map's side");
    let held = saved.tile_x == OFF_MAP || saved.tile_y == OFF_MAP;
    let on_map = (0..side).contains(&saved.tile_x) && (0..side).contains(&saved.tile_y);
    let of_its_sort = class.is_some_and(|(number, class)| {
        class.present && crate::units::is_complex(class, number) == saved.complex
    });
    let known = player.is_some() && of_its_sort;
    assert!(side > 0, "a map");
    assert!(!held || !on_map, "off the map is no tile of it");
    !known || !(held || on_map)
}

/// What becomes of one unit entry: kept when the world never had the unit, emptied when it
/// died or was made anew, otherwise placed where it stands with its share of hit points. A unit
/// made anew has another id (`World::rebuild_as_new`) and an entry of its own: the old one, left
/// as the file had it, loaded as a second unit beside it, and an old garrison took the citizens
/// its goal lists back into its set (006139e8).
fn rewrite_of(world: &World<'_>, saved: &SavedUnit, hint: &mut u32) -> scenario::rewrite::Rewrite {
    use scenario::rewrite::{Placement, Rewrite};
    let Some(index) = find(world, saved.unit_id, hint) else {
        // A projectile's record is the world's while it flies or lies, and gone after
        // (`crate::shot_entries`).
        let projectile = crate::shot_entries::is_projectile(world, saved.class_id);
        let flies = world.projectile_ids().any(|id| id == saved.unit_id);
        let keeps = if projectile { flies } else { refuses(world, saved) };
        return if keeps { Rewrite::Keep } else { Rewrite::Remove };
    };
    let unit = &world.units()[crate::map::index(index)];
    // A body and a felled tree stay in the file, at no hit points (`crate::restore_state`).
    if world.leaves_no_entry(unit) {
        return Rewrite::Remove;
    }
    let full = world.kind(unit.owner, unit.class).hit_points.max(1);
    let share = crate::save_record::signed_ratio(unit, full);
    let resource = Some(resource_of(world, unit, saved.resource_type));
    // `SetConstructionFinished_005eff65` sets the byte when a site is finished.
    let finished = saved.complex.then_some(!unit.foundation);
    let placement = if unit.held {
        let tile = (OFF_MAP, OFF_MAP);
        Placement { tile, hit_points: share, translation: None, resource, finished }
    } else {
        let tile = tile_of(world, unit, true);
        let translation = saved.complex.then_some((unit.x, unit.y));
        Placement { tile, hit_points: share, translation, resource, finished }
    };
    assert!(
        (share >= 0.0 || unit.spent()) && share.is_finite(),
        "a share of the class's hit points"
    );
    assert_eq!(saved.unit_id, unit.id, "the entry's unit");
    assert_eq!(placement.translation.is_some(), saved.complex && !unit.held, "complex on the map");
    Rewrite::Update(placement)
}

/// The `EEUnit` resource fields a unit's entry keeps, as [`restore_resource`] reads them back:
/// a resource's amount left under the type `kept` (the file's) or the one a trigger gave it, a gatherer's load and its type
/// (kept with an empty load once it has carried one), or an empty load under `kept`.
pub(crate) fn resource_of(world: &World<'_>, unit: &crate::units::Unit, kept: u32) -> (u32, i32) {
    let resource = world.class_of(unit).carry_capacity <= 0.0;
    let (kind, amount) = if unit.given_type > 0 {
        (u32::from(unit.given_type), unit.amount)
    } else if resource {
        (kept, unit.amount)
    } else if unit.load > 0 || (2..=6).contains(&unit.load_type) {
        (u32::from(unit.load_type), unit.load)
    } else {
        (kept, 0)
    };
    let amount = i32::try_from(amount).unwrap_or(i32::MAX);
    assert!(amount >= 0, "an amount is never negative");
    assert!(resource || unit.load == 0 || (2..=6).contains(&kind), "a load is a stockpile's");
    (kind, amount)
}

/// The tile a unit's entry keeps (`u+0x1c`), with `lowest`: the lowest tile of its footprint,
/// for a complex unit (the campaigns' buildings stand at their tile plus half their size) and a
/// plain one alike, as [`load`] puts it back. Without it, the tile the unit's centre is on.
pub(crate) fn tile_of(world: &World<'_>, unit: &crate::units::Unit, lowest: bool) -> (i32, i32) {
    let size = world.class(unit.class).map_or(1, |c| c.tile_size.clamp(1, 16));
    // A flier off the map stands on the map's nearest tile (`crate::off_map`).
    let footprint = lowest && unit.off_map.is_none();
    let (x, y) = if footprint { unit.kept_corner(size) } else { unit.tile() };
    let tile = (i32::try_from(x).expect("on the map"), i32::try_from(y).expect("on the map"));
    assert!(tile.0 >= 0 && tile.1 >= 0, "a tile of the grid");
    assert!(!unit.held, "a unit on the map");
    // The footprint's lowest tile lies at or below the unit's own on each axis.
    let below = x <= unit.tile().0 && y <= unit.tile().1;
    assert!(below || unit.kept_tile.is_some(), "the corner below the centre");
    tile
}

/// The settings the world chunk takes from the world, as `EEPWorldHelper::EEPWorldHelper`
/// (0053fc80) copies them.
pub fn played(world: &World<'_>) -> scenario::world::Played {
    let played = scenario::world::Played {
        population_limit: world.population_limit,
        wonders_needed: u32::from(world.wonders_needed),
        victory_allowed: world.conquest,
        time_of_day: world.sun(),
        game_speed: world.speed(),
        herd_counter: world.herds.last_id,
        unit_improvements: world.options.unit_improvements,
        teams_locked: world.options.teams_locked,
        cheats_allowed: world.options.cheats_allowed,
        town_counter: world.options.town_counter,
    };
    assert!(played.game_speed > 0.0, "a running game");
    assert!(played.time_of_day.is_finite(), "a time of day");
    played
}

/// Writes the world's population limit, wonders needed, victory setting, time of day, speed,
/// game flags and last town and herd ids, and the water byte as 0, into an unpacked world chunk of version `version`, in place, as
/// `EEPWorldHelper::EEPWorldHelper` (0053fc80) takes them (`scenario::world::set_settings`).
pub fn save_settings(
    world: &World<'_>,
    chunk: &mut [u8],
    version: (u32, u32),
) -> Result<(), scenario::Error> {
    let played = played(world);
    scenario::world::set_settings(chunk, version, played)?;
    assert!(played.wonders_needed <= u32::from(crate::victory::WONDERS_MAX), "the game's limit");
    assert!(played.population_limit <= 100_000, "a limit of the lobby's order");
    let again = scenario::world::read(chunk, version)?;
    assert_eq!(again.victory_allowed, world.conquest, "victory reads back");
    Ok(())
}

/// The physics tick (`EEPhysics+0x80`) a game saved now holds, for one that started from a file
/// whose physics were `before`: the original restores the file's count and adds one a tick
/// (00546c63), so it is the file's and what the world has run since ([`ticks_since`]). The
/// world's own tick for a file whose clock does not read.
pub fn physics_tick_since(world: &World<'_>, before: &Physics) -> u32 {
    let ran = ticks_since(world, before);
    let tick = ran.map_or(world.tick(), |ran| before.physics_tick.wrapping_add(ran));
    assert!(ran.is_some() || tick == world.tick(), "the world's own without a clock");
    assert!(ran.is_none_or(|ran| tick.wrapping_sub(before.physics_tick) == ran), "counted on");
    tick
}

/// The physics ticks `world` has run since it started from a file whose physics were `before`:
/// its tick past the one the file's clock gave it ([`tick_at`], at the rate every world starts
/// with and the file's speed, as [`load`] takes it). `None` for a file whose clock does not
/// read, or a world that is not past it.
pub fn ticks_since(world: &World<'_>, before: &Physics) -> Option<u32> {
    // The file's step is the milliseconds of a second at its speed over its rate; the speeds
    // are tenths and quarters, so ten thousandths take the quotient's rounding off.
    #[allow(clippy::cast_precision_loss, reason = "a small rate")]
    let speed = before.milliseconds_per_tick * before.rate as f32 * 10.0;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "saturates")]
    #[allow(clippy::cast_precision_loss, reason = "small, or refused below")]
    let speed = (speed + 0.5) as u32 as f32 / 10_000.0;
    let speeds = crate::time::SPEED_MIN..=crate::time::SPEED_MAX;
    // A file's clock is read at the rate a world starts with, whatever the network has set since
    // ([`load`]'s own step): at the rate of the moment a game started at another tick.
    let step = crate::time::Step::STANDARD;
    let step = if speeds.contains(&speed) { step.with_speed(speed) } else { step };
    let started = tick_at(before, step.milliseconds);
    let ran = started.and_then(|tick| world.tick().checked_sub(tick));
    assert!(ran.is_none_or(|ran| ran <= world.tick()), "no more than the world's own");
    ran
}

/// The timer's interval (`+0x54`) and its tick in seconds (`+0x50`) at `rate` whole ticks a
/// second: `SetRate` (00553663) takes the reciprocal of the rate byte a communications tick
/// carries as an `f32`, and floors its milliseconds. The world keeps only the whole rate, one
/// below the byte for some ([`crate::time::whole_rate`]: byte 15 runs 14 ticks a second at 66 ms),
/// so the byte is the one that gives it, the lower where two do **[port: 12 and 13 both run
/// 12]**. Nothing in the simulation reads either.
fn timer_of(rate: u32) -> (f32, u32) {
    let byte = u8::try_from(rate).unwrap_or(u8::MAX).max(1);
    let own = u32::from(byte) == rate && crate::time::whole_rate(byte) == rate;
    let byte = if own { byte } else { byte.saturating_add(1) };
    #[allow(clippy::cast_possible_truncation, reason = "the f32 argument")]
    let seconds = (1.0 / f64::from(byte)) as f32;
    #[allow(clippy::cast_possible_truncation, reason = "fstp dword")]
    let milliseconds = (f64::from(seconds) * 1000.0) as f32;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "3 to 1000")]
    let interval = milliseconds as u32; // Positive, so truncation is the floor.
    assert!(seconds > 0.0, "time runs forward");
    assert!((3..=1000).contains(&interval), "a second at most");
    (seconds, interval)
}

/// Writes the world's clock into an unpacked multiplayer chunk of version `version`, in place:
/// its game clock (`+0x94`), which [`tick_of`] reads back as the same tick at the standard step
/// while it is exact in an `f32` (ticks below 335,544, four and a half hours), the generator's
/// state, which [`load`] takes back from a file saved past time 0, the area effects' beat, the
/// civilization timer's flags, whether the game ended and the physics tick
/// ([`physics_tick_since`]).
pub fn save_clock(
    world: &World<'_>,
    chunk: &mut [u8],
    version: (u32, u32),
) -> Result<(), scenario::Error> {
    let milliseconds = world.game_clock().milliseconds();
    let physics_tick = physics_tick_since(world, &scenario::physics::read(chunk, version)?);
    scenario::physics::set_physics_tick(chunk, version, physics_tick)?;
    scenario::physics::set_game_milliseconds(chunk, version, milliseconds)?;
    scenario::physics::set_random_state(chunk, version, world.random_state())?;
    // What play changes beside: the area effects' beat (`+0x9c`), the civilization timer's
    // flags and whether the game ended (`EEPhysics::Save`), which the file the game started
    // from held as they were then.
    let play = (world.area_beat(), world.civilization_timer_bytes(), world.over());
    scenario::physics::set_play_state(chunk, version, play)?;
    // The ticks the file started from owed have run: a game loaded from this one owes none.
    scenario::physics::set_owed_ticks(chunk, version, 0)?;
    let read_back = scenario::physics::read(chunk, version)?;
    assert_eq!(read_back.random_state, world.random_state(), "the generator reads back");
    #[allow(clippy::cast_precision_loss, reason = "compared only where exact")]
    let standard = milliseconds == world.tick() as f32 * world.time_step().milliseconds;
    let exact = standard && u64::from(world.tick()) * 50 < 1 << 24;
    assert!(
        !exact || tick_at(&read_back, world.time_step().milliseconds) == Some(world.tick()),
        "the tick reads back"
    );
    assert!(read_back.game_milliseconds >= 0.0, "a clock that ran forward");
    assert_eq!(read_back.game_milliseconds.to_bits(), milliseconds.to_bits(), "written as given");
    Ok(())
}

/// The multiplayer chunk's fields with what the world holds written over `machine`, this
/// machine's physics and communications as its loop keeps them (`EEPhysics::Save` 0054744b,
/// `RTSPhysics::Save` 00553593): the generator's state (`+0x18`), the rate and everything the
/// step derives from it and the speed (`SetTimeStep` 005476c1: `+0x50`, `+0x54`, `+0x58`,
/// `+0x88`, `+0x8c`, `+0x98`), the game clock (`+0x94`), the area effects' beat (`+0x9c`), the
/// civilization timer's flags (`+0xe3..+0xe5`) and whether the game ended (`+0xe6`). The rest,
/// the timer's run count and the real-time stamps among them, is the machine's own
/// (`notes/saved-games-format.md` 3).
pub fn multiplayer_fields(
    world: &World<'_>,
    machine: &scenario::physics_fields::Fields,
) -> scenario::physics_fields::Fields {
    let step = world.time_step();
    let mut fields = *machine;
    fields.rts.random_state = world.random_state();
    fields.rts.rate = step.rate;
    (fields.rts.seconds_per_tick, fields.rts.interval_milliseconds) = timer_of(step.rate);
    fields.ee.floats_84[1] = step.ticks_per_second;
    fields.ee.floats_84[2] = step.seconds;
    fields.ee.milliseconds_per_tick = step.milliseconds;
    fields.ee.game_milliseconds = world.game_clock().milliseconds();
    fields.ee.float_9c = world.area_beat();
    fields.ee.bytes_e3 = world.civilization_timer_bytes();
    fields.ee.byte_e6 = Some(u8::from(world.over()));
    assert!(step.rate > 0, "a running physics");
    assert!(fields.ee.game_milliseconds >= 0.0, "a clock that ran forward");
    fields
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use crate::world::tests::Fixture;
    use std::vec::Vec;

    /// The timer as `SetRate` leaves it for a communications tick's rate byte: 15 runs 14 whole
    /// ticks a second at 66 ms, as the original's files hold them, 20 runs 20 at 50 ms; and a
    /// byte whose whole rate is its own keeps it.
    #[test]
    fn the_timer_s_interval_is_the_rate_byte_s() {
        assert_eq!(timer_of(crate::time::whole_rate(15)), (1.0 / 15.0, 66), "14 at 66 ms");
        assert_eq!(timer_of(20), (0.05, 50));
        assert_eq!(timer_of(12).1, 83, "the lower of 12 and 13");
        assert_eq!(timer_of(crate::time::whole_rate(1)), (1.0, 1000));
        for byte in 1..=u8::MAX {
            let rate = crate::time::whole_rate(byte);
            let (seconds, _) = timer_of(rate);
            assert!(seconds >= 1.0 / f32::from(byte), "the byte's own, or the lower one's");
        }
    }

    /// A unit of a file stands on the tile its record names, wherever its position lies: an even
    /// building half a tile off its footprint's middle keeps the corner written, and a marker
    /// tiles away the tile written, until it moves. The port's own save keeps both.
    #[test]
    fn a_file_s_unit_stands_on_its_record_s_tile() {
        let mut fixture = Fixture::sized(32);
        (fixture.classes[4].unit_class, fixture.classes[4].tile_size) = (2, 2);
        let mut other = Fixture::sized(32);
        (other.classes[4].unit_class, other.classes[4].tile_size) = (2, 2);
        let mut world = fixture.world(1);
        let filed = |id, tile| crate::units::Filed { id, finished: true, tile };
        let (house, marker, plain) = (1 << 24 | 5, 1 << 24 | 6, 1 << 24 | 7);
        world.spawn_filed(1, 4, (20.5, 17.5), None, filed(house, (19, 16))).unwrap();
        world.spawn_filed(1, 1, (16.5, 16.5), None, filed(marker, (12, 20))).unwrap();
        world.spawn_filed(1, 1, (18.5, 18.5), None, filed(plain, (18, 18))).unwrap();
        let mut bytes = std::vec![0u8; 1 << 22];
        let length = crate::save::save(&world, &mut bytes).unwrap() as usize;
        let mut loaded = other.world(2);
        crate::save::load(&mut loaded, &bytes[..length]).unwrap();
        for world in [&mut world, &mut loaded] {
            let unit = |world: &World<'_>, id| *world.unit(id).expect("placed");
            assert_eq!(world.anchor(&unit(world, house)), (19, 16), "its written corner");
            assert_eq!(tile_of(world, &unit(world, house), true), (19, 16), "saved again");
            assert_eq!(unit(world, marker).tile(), (12, 20), "its written tile");
            assert_eq!((unit(world, marker).x, unit(world, marker).y), (16.5, 16.5), "its place");
            assert_eq!(unit(world, plain).kept_tile, None, "the position's own");
            let index = world.index_of(marker).unwrap();
            world.relocate(index, 16.6, 16.5);
            assert_eq!(unit(world, marker).tile(), (16, 16), "its position's once it moves");
        }
    }

    /// A file is a scenario's when its name ends in the scenario extension, in any case, as
    /// `EEIsScenarioFile` (0053db0c) lowers both before comparing; a saved game's `.ees`, a
    /// name shorter than the extension and the extension inside a name are not.
    #[test]
    fn scenario_files_are_known_by_their_extension() {
        assert!(is_scenario_file("game/campaigns/een1ve1s_the battle of waterloo.scn"));
        assert!(is_scenario_file("Data\\Scenarios\\PARITY.SCN"));
        assert!(is_scenario_file(".scn"));
        assert!(!is_scenario_file("data\\Saved Games\\AutoSave1.ees"));
        assert!(!is_scenario_file("scn"));
        assert!(!is_scenario_file("a.scn.ees"));
        assert!(!is_scenario_file(""));
    }

    fn words(bytes: &mut Vec<u8>, values: &[u32]) {
        values.iter().for_each(|value| bytes.extend_from_slice(&value.to_le_bytes()));
    }

    fn string(bytes: &mut Vec<u8>, text: &[u8]) {
        words(bytes, &[u32::try_from(text.len()).unwrap() + 1]);
        bytes.extend_from_slice(text);
        bytes.push(0);
    }

    /// A normal player as `EEPlayer::Load` reads it (`notes/scenario-players-format.md` 2): no
    /// upgrades and no tech tree, `units` (count, encoded entries) in bucket 0, the stockpile,
    /// and stance 1 (war) toward every other slot.
    fn player(bytes: &mut Vec<u8>, index: u32, units: (u32, &[u8]), stockpile: [u32; 7]) {
        player_out(bytes, (index, false), units, stockpile);
    }

    /// [`player`], out of the game (`+0x467`) as asked.
    fn player_out(
        bytes: &mut Vec<u8>,
        (index, out): (u32, bool),
        units: (u32, &[u8]),
        stockpile: [u32; 7],
    ) {
        words(bytes, &[0]);
        words(bytes, &[0; 10]);
        words(bytes, &[0, 16]);
        bytes.extend_from_slice(&[0, 0]);
        words(bytes, &[7, index, 0, 0, 0]);
        string(bytes, b"Player");
        words(bytes, &[units.0, units.0]);
        bytes.extend_from_slice(units.1);
        words(bytes, &[0; 127]);
        bytes.push(u8::from(out));
        words(bytes, &[0]);
        bytes.push(0);
        words(bytes, &[0, 7]);
        words(bytes, &stockpile);
        words(bytes, &[0]);
        string(bytes, b"Human");
        words(bytes, &[0, 0, 0, 0]);
        for slot in 0..scenario::players::DIPLOMACY_SLOTS {
            words(bytes, &[u32::from(slot != index)]);
            bytes.push(0);
        }
        words(bytes, &[0, 0, 0, 0, 0, 0]);
        bytes.push(0);
        words(bytes, &[0, 0, 0, 0]);
        bytes.extend_from_slice(&[0, 0]);
        string(bytes, b"");
        words(bytes, &[0; 40]);
        string(bytes, b"");
        words(bytes, &[0; 12]);
    }

    /// A fresh file's town points take their serials from the player's own next serial
    /// (`RTSPlayer::Load` 0055fc01, `+0x458`), as the units made after them do, not from past
    /// its last unit: the original's dumps of the basics have them at 200 on after a last unit
    /// of 0x1e (`notes/parity.md` 9). Two buildings make a town of two points; the units are
    /// 5 and 6 and the file's next serial is 200.
    #[test]
    fn a_files_town_points_take_its_next_serials() {
        let mut fixture = Fixture::sized(64);
        let point = usize::from(crate::start::PATH_POINT);
        fixture.classes.resize(point + 1, crate::classes::Class::default());
        (fixture.classes[point].present, fixture.classes[point].hit_points) = (true, 1);
        fixture.classes[4].unit_class = 2;
        let mut units = Vec::new();
        complex_unit(&mut units, (4, (40, 64), 1 << 24 | 5), [40.5, 64.5]);
        complex_unit(&mut units, (4, (46, 64), 1 << 24 | 6), [46.5, 64.5]);
        let mut chunk = Vec::new();
        words(&mut chunk, &[2, 2, 1]);
        player(&mut chunk, 0, (0, &[]), [0; 7]);
        let serial_at = chunk.len() + 4 * (1 + 10 + 2) + 2;
        player(&mut chunk, 1, (2, &units), [0; 7]);
        chunk[serial_at..serial_at + 4].copy_from_slice(&200u32.to_le_bytes());
        let mut world = fixture.world(1);
        load(&mut world, &chunk, None, None).unwrap();
        let ids: Vec<u32> = world.town_points().iter().map(|p| p.id).collect();
        assert_eq!(ids, [1 << 24 | 200, 1 << 24 | 201]);
        assert_eq!(world.spawn(1, 1, 50.5, 70.5, None).unwrap(), 1 << 24 | 202, "then the next");
        // The same game saved in play. Its file has no path point, so `RefreshPatrolGroup`
        // (004a7054, at the end of each player's `Update` 0055a091) finds no group and makes the
        // points anew, their draws the first from the file's word (`RTSPhysics::Restore`):
        // nothing on the way asks the clock (0052599b, 0052f327, 0052e7c8, 0065f4c6).
        let mut saved_physics = physics(5000.0);
        saved_physics.random_state = 0x0bad_cafe;
        let mut drawn = fixture.world(1);
        drawn.resume_random(0x0bad_cafe);
        drawn.make_town_point(1, (40, 64));
        drawn.make_town_point(1, (46, 64));
        let after = drawn.random_state();
        let points = [0, 1].map(|at| drawn.town_points()[at].carried_milliseconds);
        let mut world = fixture.world(1);
        load(&mut world, &chunk, Some(&saved_physics), None).unwrap();
        assert!(world.tick() > 0, "in play");
        let ids: Vec<u32> = world.town_points().iter().map(|p| p.id).collect();
        assert_eq!(ids, [1 << 24 | 200, 1 << 24 | 201], "made as at the start");
        assert_eq!([0, 1].map(|at| world.town_points()[at].carried_milliseconds), points);
        assert_eq!(world.random_state(), after, "two points' draws past the file's word");
        // Kept as saved, for a check against the file, it is the file's and nothing more.
        let mut world = fixture.world(1);
        world.keep_as_saved();
        load(&mut world, &chunk, Some(&saved_physics), None).unwrap();
        assert_eq!((world.random_state(), world.town_points().len()), (0x0bad_cafe, 0));
    }

    /// The record of a player past the players in use stays out of the world with its units: a
    /// scenario whose "Max Players" the editor lowered keeps them in its file
    /// (`CreatePlayers_0052f327` deletes such a record once the units of the others are placed,
    /// and `GameStateTakePlayerHelper_0053e2a3` takes it out of every ally list). Its two
    /// buildings make no town and draw nothing, and a save leaves their entries as they were.
    #[test]
    fn a_record_past_the_players_in_use_stays_out() {
        let mut fixture = Fixture::sized(64);
        fixture.players = 3;
        let point = usize::from(crate::start::PATH_POINT);
        fixture.classes.resize(point + 1, crate::classes::Class::default());
        (fixture.classes[point].present, fixture.classes[point].hit_points) = (true, 1);
        fixture.classes[4].unit_class = 2;
        let file = |in_use: u32| {
            let (mut own, mut past, mut chunk) = (Vec::new(), Vec::new(), Vec::new());
            complex_unit(&mut own, (4, (40, 64), 1 << 24 | 5), [40.5, 64.5]);
            complex_unit(&mut own, (4, (46, 64), 1 << 24 | 6), [46.5, 64.5]);
            complex_unit(&mut past, (4, (54, 64), 2 << 24 | 5), [54.5, 64.5]);
            complex_unit(&mut past, (4, (60, 64), 2 << 24 | 6), [60.5, 64.5]);
            words(&mut chunk, &[3, in_use, 1]);
            player(&mut chunk, 0, (0, &[]), [0; 7]);
            player(&mut chunk, 1, (2, &own), [0; 7]);
            player(&mut chunk, 2, (2, &past), [0; 7]);
            chunk
        };
        let mut all = fixture.world(1);
        let loaded = load(&mut all, &file(3), None, None).unwrap();
        assert_eq!((loaded.placed, loaded.set_aside), (4, 0), "every player in use");
        assert_eq!(all.town_points().len(), 4, "two towns of two points");
        let chunk = file(2);
        let mut alone = fixture.world(1);
        alone.make_town_point(1, (40, 64));
        alone.make_town_point(1, (46, 64));
        let drawn = alone.random_state();
        let mut world = fixture.world(1);
        let loaded = load(&mut world, &chunk, None, None).unwrap();
        assert_eq!((loaded.placed, loaded.set_aside, loaded.refused), (2, 2, 0));
        assert!(world.units().iter().all(|unit| unit.owner == 1), "the player's in use alone");
        assert_eq!(world.town_points().len(), 2, "and its town's points");
        assert_eq!(world.random_state(), drawn, "those points' draws alone");
        world.set_war(1, 2, false);
        world.set_war(2, 1, false);
        assert_eq!(world.allies_of(1, &mut [0; crate::world::PLAYER_COUNT_MAX]), 0);
        let (mut scratch, mut out) = (std::vec![0; 1 << 16], std::vec![0; 1 << 16]);
        let saved = save_players(&world, &chunk, &mut scratch, &mut out).unwrap();
        let mut left = 0;
        scenario::players::read(&out[..saved.length as usize], &mut |_| {}, &mut |unit| {
            left += u32::from(unit.owner == 2);
        })
        .unwrap();
        assert_eq!(left, 2, "its entries are the file's");
    }

    /// A unit entry of class 1 (the fixture's fighter).
    fn unit(bytes: &mut Vec<u8>, tile: (i32, i32), id: u32, health: f32) {
        unit_of(bytes, (1, tile, id), health, (0, 0));
    }

    /// The fixture's tree, its one class of simple units.
    const TREE: u32 = 3;

    /// A unit entry of `class`, simple for the tree and complex for any other as the original
    /// saves them, with its resource type and amount (`+0x38`, `+0x40`), on its tile's centre.
    fn unit_of(
        bytes: &mut Vec<u8>,
        (class, (x, y), id): (u32, (i32, i32), u32),
        health: f32,
        (kind, amount): (u32, u32),
    ) {
        if class != TREE {
            // The words after the class, two flags, the tile, the id and three flags.
            let at = bytes.len() + 4 + 2 + 12 + 3;
            #[allow(clippy::cast_precision_loss, reason = "a small map")]
            let centre = [x as f32 + 0.5, y as f32 + 0.5];
            complex_unit(bytes, (class, (x, y), id), centre);
            for (word, value) in [kind, health.to_bits(), amount].into_iter().enumerate() {
                bytes[at + 4 * word..][..4].copy_from_slice(&value.to_le_bytes());
            }
            return;
        }
        words(bytes, &[class]);
        bytes.extend_from_slice(&[1, 0]);
        words(
            bytes,
            &[u32::from_le_bytes(x.to_le_bytes()), u32::from_le_bytes(y.to_le_bytes()), id],
        );
        bytes.extend_from_slice(&[0, 0, 1]);
        words(bytes, &[kind, health.to_bits(), amount, 0]);
    }

    /// An entry of the other sort than its class makes no unit (`EEPlayer::RestoreUnit`
    /// 00558cdd): a fighter written as a simple unit and a tree written as a complex one, beside
    /// one of each as they should be. A save keeps the entries it could not use.
    #[test]
    fn an_entry_of_the_other_sort_makes_no_unit() {
        let mut units = Vec::new();
        let id = |serial: u32| 1 << 24 | serial;
        unit(&mut units, (5, 6), id(5), 1.0);
        unit_of(&mut units, (TREE, (6, 5), id(6)), 1.0, (3, 7));
        let simple = units.len();
        unit_of(&mut units, (TREE, (7, 6), id(7)), 1.0, (0, 0));
        units[simple..simple + 4].copy_from_slice(&1u32.to_le_bytes());
        complex_unit(&mut units, (TREE, (8, 6), id(8)), [8.5, 6.5]);
        let mut bytes = Vec::new();
        words(&mut bytes, &[2, 2, 1]);
        player(&mut bytes, 0, (0, &[]), [0; 7]);
        player(&mut bytes, 1, (4, &units), [0; 7]);
        let mut fixture = Fixture::new();
        let mut world = fixture.world(1);
        let loaded = load(&mut world, &bytes, None, None).unwrap();
        assert_eq!((loaded.placed, loaded.refused), (2, 2), "{loaded:?}");
        assert!(world.unit(id(5)).is_some() && world.unit(id(6)).is_some(), "as they should be");
        assert!(world.unit(id(7)).is_none() && world.unit(id(8)).is_none(), "the other sort");
        let (mut scratch, mut out) = (std::vec![0; 16384], std::vec![0; 16384]);
        let saved = save_players(&world, &bytes, &mut scratch, &mut out).unwrap();
        let mut entries = 0;
        scenario::players::read(&out[..saved.length as usize], &mut |_| {}, &mut |_| entries += 1)
            .unwrap();
        assert_eq!(entries, 4, "the file's entries kept");
    }

    /// A saved resource keeps what it had left and a saved gatherer its load
    /// (`EEUnit::Restore` 00616dd5 reads `+0x38` and `+0x40` back as they were written): a
    /// tree (class 3, twenty when made) saved with 7 wood and a citizen (class 2) carrying 3
    /// wood load as 7 and as a load of 3 of type 3. Written back after the citizen gives one
    /// more and the tree loses two, they load again as 5 and 4.
    #[test]
    fn saved_resources_keep_their_amounts() {
        let mut fixture = Fixture::new();
        let mut bytes = Vec::new();
        words(&mut bytes, &[2, 2, 1]);
        player(&mut bytes, 0, (0, &[]), [0; 7]);
        let mut units = Vec::new();
        unit_of(&mut units, (3, (5, 6), 1 << 24 | 5), 1.0, (3, 7));
        unit_of(&mut units, (2, (6, 5), 1 << 24 | 6), 1.0, (3, 3));
        player(&mut bytes, 1, (2, &units), [0; 7]);
        let (tree, citizen) = (1 << 24 | 5, 1 << 24 | 6);
        let mut world = fixture.world(1);
        let loaded = load(&mut world, &bytes, None, None).unwrap();
        assert_eq!(loaded.placed, 2, "{loaded:?}");
        assert_eq!(world.unit(tree).map(|u| (u.amount, u.load)), Some((7, 0)), "7 left");
        let carried = world.unit(citizen).map(|u| (u.load, u.load_type));
        assert_eq!(carried, Some((3, 3)), "3 wood carried");
        let (at_tree, at_citizen) =
            (world.index_of(tree).unwrap(), world.index_of(citizen).unwrap());
        world.units[at_tree as usize].amount = 5;
        world.units[at_citizen as usize].load = 4;
        let (mut scratch, mut out) = (std::vec![0; 8192], std::vec![0; 8192]);
        let saved = save_players(&world, &bytes, &mut scratch, &mut out).unwrap();
        out.truncate(saved.length as usize);
        let mut again = fixture.world(1);
        load(&mut again, &out, None, None).unwrap();
        assert_eq!(again.unit(tree).map(|u| u.amount), Some(5), "the tree's amount written");
        let carried = again.unit(citizen).map(|u| (u.load, u.load_type));
        assert_eq!(carried, Some((4, 3)), "the citizen's load written");
    }

    /// The world (no units) and player 1 with a fighter at half health on tile (5, 6) and one
    /// held off the map.
    fn players_chunk() -> Vec<u8> {
        let mut bytes = Vec::new();
        words(&mut bytes, &[2, 2, 1]);
        player(&mut bytes, 0, (0, &[]), [0; 7]);
        let mut units = Vec::new();
        unit(&mut units, (5, 6), 1 << 24 | 5, 0.5);
        unit(&mut units, (OFF_MAP, OFF_MAP), 1 << 24 | 9, 1.0);
        player(&mut bytes, 1, (2, &units), [0, 0, 10, 20, 30, 40, 50]);
        bytes
    }

    /// A world chunk with no teams: a limit of 120, two wonders, victory allowed.
    fn world_chunk() -> Vec<u8> {
        let mut bytes = Vec::new();
        words(&mut bytes, &[0, 2, 0.35f32.to_bits()]);
        bytes.push(0);
        words(&mut bytes, &[1.0f32.to_bits(), 120, 1.5f32.to_bits()]);
        bytes.extend_from_slice(&[1, 0, 0, 0]);
        words(&mut bytes, &[64]);
        bytes.extend_from_slice(&[0, 0]);
        words(&mut bytes, &[0]);
        bytes.extend_from_slice(&[0, 0]);
        bytes
    }

    /// A complex unit's entry as `EEComplexUnit::Restore` reads it: every list empty, no goal
    /// queues, its transformation the identity moved to `at`.
    fn complex_unit(bytes: &mut Vec<u8>, spec: (u32, (i32, i32), u32), at: [f32; 2]) {
        complex_unit_with(bytes, spec, at, None);
    }

    /// As [`complex_unit`], with one goal queue holding `goal` (its type byte and fields) when
    /// one is given.
    fn complex_unit_with(
        bytes: &mut Vec<u8>,
        spec: (u32, (i32, i32), u32),
        at: [f32; 2],
        goal: Option<&[u8]>,
    ) {
        complex_unit_linked(bytes, spec, at, goal, (&[], 0, 0));
    }

    /// As [`complex_unit_with`], with `links`: the occupant list (the third id list), the
    /// holder `+0x1d8` and the reference `+0x1e0`.
    fn complex_unit_linked(
        bytes: &mut Vec<u8>,
        (class, tile, id): (u32, (i32, i32), u32),
        at: [f32; 2],
        goal: Option<&[u8]>,
        (occupants, holder, reference): (&[u32], u32, u32),
    ) {
        words(bytes, &[class]);
        bytes.extend_from_slice(&[1, 1]);
        let signed = |v: i32| u32::from_le_bytes(v.to_le_bytes());
        words(bytes, &[signed(tile.0), signed(tile.1), id]);
        bytes.extend_from_slice(&[0, 0, 1]);
        words(bytes, &[0, 0.5f32.to_bits(), 0, 0]);
        words(bytes, &[0, 0, u32::try_from(occupants.len()).unwrap()]);
        words(bytes, occupants);
        words(bytes, &[0, 0, 0, 0]);
        let mut transform = [0.0f32; 16];
        (transform[0], transform[5], transform[10], transform[15]) = (1.0, 1.0, 1.0, 1.0);
        (transform[3], transform[7]) = (at[0], at[1]);
        transform.iter().for_each(|v| words(bytes, &[v.to_bits()]));
        bytes.extend_from_slice(&[0; 1 + 4 + 4 + 12 + 12 + 8 + 4 + 4 + 12]);
        words(bytes, &[holder, 0]);
        words(bytes, &[0]);
        bytes.extend_from_slice(&[0; 120 + 31 + 4]);
        words(bytes, &[reference]);
        bytes.extend_from_slice(&[0; 21 - 8 + 35]);
        if let Some(goal) = goal {
            words(bytes, &[1, 1]);
            bytes.extend_from_slice(goal);
            bytes.extend_from_slice(&[0; 4 + 4 + 1]);
        } else {
            words(bytes, &[0]);
        }
        bytes.extend_from_slice(&[0; 16]);
        words(bytes, &[0]);
        bytes.extend_from_slice(&[0; 31 + 44]);
        words(bytes, &[0]);
        bytes.extend_from_slice(&[0; 24]);
    }

    /// A multiplayer chunk as a version 0.0xe7 game writes it, its clock at zero.
    fn physics_chunk() -> Vec<u8> {
        let mut bytes = std::vec![0u8; 140];
        bytes[13..17].copy_from_slice(&22u32.to_le_bytes());
        bytes[17..21].copy_from_slice(&44u32.to_le_bytes());
        bytes
    }

    /// Player 1 with a fighter at half health standing off its tile's centre, a town centre
    /// (three tiles wide) whose tile is its footprint's corner, and a plain fighter held off
    /// the map.
    fn standing_chunk() -> Vec<u8> {
        let mut bytes = Vec::new();
        words(&mut bytes, &[2, 2, 1]);
        player(&mut bytes, 0, (0, &[]), [0; 7]);
        let mut units = Vec::new();
        complex_unit(&mut units, (1, (5, 6), 1 << 24 | 5), [5.25, 6.75]);
        complex_unit(&mut units, (4, (4, 3), 1 << 24 | 6), [5.5, 4.5]);
        unit(&mut units, (OFF_MAP, OFF_MAP), 1 << 24 | 9, 1.0);
        player(&mut bytes, 1, (3, &units), [0, 0, 10, 20, 30, 40, 50]);
        bytes
    }

    /// What a world holds that a saved game keeps: the tick, each living unit's id, place
    /// (exact for complex units) and hit points, and player 1's stockpile.
    type Kept = (u32, Vec<(u32, f32, f32, u32, bool)>, [i32; 7]);

    fn kept(world: &World<'_>) -> Kept {
        let units = world
            .units()
            .iter()
            .filter(|u| u.alive)
            .map(|u| (u.id, u.x, u.y, u.hit_points, u.held))
            .collect();
        (world.tick(), units, world.player(1).unwrap().stockpile)
    }

    /// Complex units stand where their transformation puts them, not on their tile's centre,
    /// and a world played on from a saved game is written back and loads again as it was: the
    /// clock, every living unit with its id, place and health (one hit point of rounding), the
    /// one play made added, the dead one emptied, and the stockpile and settings, the game flags
    /// and the town counter among them (0053fc80 and 0053fe1f).
    #[test]
    fn a_world_saves_and_loads_back() {
        let mut fixture = Fixture::new();
        let chunk = standing_chunk();
        let (mut world_bytes, mut physics_bytes) = (world_chunk(), physics_chunk());
        let version = (0, 231);
        let (before, saved) = {
            let mut world = fixture.world(1);
            let settings = scenario::world::read(&world_bytes, version).unwrap();
            load(&mut world, &chunk, Some(&physics(1234.5)), Some(&settings)).unwrap();
            let fighter = world.unit(1 << 24 | 5).unwrap();
            assert_eq!((fighter.x, fighter.y), (5.25, 6.75), "where it stands");
            assert_eq!(world.unit(1 << 24 | 6).map(|u| (u.x, u.y)), Some((5.5, 4.5)));
            let new = world.spawn(1, 1, 8.5, 3.25, None).unwrap();
            let dying = world.index_of(1 << 24 | 9).unwrap();
            world.units[dying as usize].hit_points = 0;
            world.kill(dying);
            world.set_stockpile(1, [0, 0, 1, 2, 3, 4, 5]);
            world.set_population_limit(300);
            // The world chunk's flags and town counter (`crate::world_options`), then changed.
            let options = world.options();
            assert_eq!((options.unit_improvements, options.cheats_allowed), (0, 0));
            // The fixture's one town is rebuilt after the file's last id, 64.
            assert_eq!((options.teams_locked, options.town_counter), (0, 65));
            world.set_options(crate::world_options::WorldOptions {
                unit_improvements: 1,
                teams_locked: 1,
                cheats_allowed: 1,
                town_counter: 66,
            });
            (0..10).for_each(|_| world.step());
            assert!(world.unit(new).is_some_and(|u| u.alive), "the new fighter lives");
            // More hit points than its class's 50 come back too, a ratio above 1.
            let at = world.index_of(new).unwrap();
            world.units[at as usize].hit_points = 70;
            let (mut scratch, mut out) = (std::vec![0; 8192], std::vec![0; 8192]);
            let saved = save_players(&world, &chunk, &mut scratch, &mut out).unwrap();
            // The one that died off the map keeps its entry, as NeoEE keeps it.
            assert_eq!((saved.added, saved.removed, saved.updated, saved.unwritten), (1, 0, 4, 0));
            save_settings(&world, &mut world_bytes, version).unwrap();
            save_clock(&world, &mut physics_bytes, version).unwrap();
            out.truncate(saved.length as usize);
            (kept(&world), out)
        };
        let settings = scenario::world::read(&world_bytes, version).unwrap();
        let physics = scenario::physics::read(&physics_bytes, version).unwrap();
        let mut world = fixture.world(1);
        let loaded = load(&mut world, &saved, Some(&physics), Some(&settings)).unwrap();
        assert_eq!((loaded.placed, loaded.held, loaded.refused), (3, 1, 0));
        let after = kept(&world);
        assert_eq!((after.0, after.2), (before.0, before.2), "the clock and the stockpile");
        assert_eq!(after.1.len(), before.1.len(), "the living units");
        for (unit, again) in before.1.iter().zip(&after.1) {
            assert_eq!((unit.0, unit.1, unit.2, unit.4), (again.0, again.1, again.2, again.4));
            assert!(unit.3.abs_diff(again.3) <= 1, "{unit:?} {again:?}");
        }
        assert_eq!(world.population_cap(1), Some(300));
        let options = world.options();
        let flags = (options.unit_improvements, options.teams_locked, options.cheats_allowed);
        // Read back, and the one town rebuilt after it.
        assert_eq!((flags, options.town_counter), ((1, 1, 1), 67), "written and read back");
    }

    /// A unit made anew in play, under a new id, is saved in place of the one the file has: the
    /// saved game loads with the new one alone. The old entry was kept as the file had it, and
    /// the unit came back twice.
    #[test]
    fn a_unit_made_anew_is_saved_once() {
        let mut fixture = Fixture::new();
        let mut chunk = Vec::new();
        words(&mut chunk, &[2, 2, 1]);
        player(&mut chunk, 0, (0, &[]), [0; 7]);
        let old = 1 << 24 | 5;
        let mut units = Vec::new();
        complex_unit(&mut units, (1, (5, 6), old), [5.5, 6.5]);
        player(&mut chunk, 1, (1, &units), [0; 7]);
        let mut world = fixture.world(1);
        load(&mut world, &chunk, None, None).unwrap();
        let index = world.index_of(old).unwrap();
        world.step();
        world.unit_mut(index).id = old + 1;
        world.rebuild_lookups();
        assert!(world.unit(old).is_none(), "no longer in the world");
        let (mut scratch, mut out) = (std::vec![0; 8192], std::vec![0; 8192]);
        let saved = save_players(&world, &chunk, &mut scratch, &mut out).unwrap();
        assert_eq!((saved.added, saved.updated, saved.removed), (1, 1, 1), "one for the other");
        out.truncate(saved.length as usize);
        let mut again = fixture.world(1);
        let loaded = load(&mut again, &out, None, None).unwrap();
        assert_eq!((loaded.placed, loaded.refused), (1, 0), "{loaded:?}");
        assert!(again.unit(old).is_none() && again.unit(old + 1).is_some(), "the new one alone");
    }

    /// Units play made of classes the file has no unit of are in the saved game (the first tank
    /// of a game begun from a scenario): a fighter's file, with a town centre, a citizen, a
    /// tree and an airplane made since, loads again with all of them where they stood. They
    /// were left out, and gone from the loaded game. The airplane keeps its airport, which no
    /// load read, and the player the tech it researched and its epoch, though the file has no
    /// tech tree: the file's own entries alone were marked.
    #[test]
    fn what_play_makes_is_saved_over_a_file_without_it() {
        let mut fixture = Fixture::new();
        fixture.classes[4].airport = true;
        fixture.classes.resize(6, fixture.classes[1]);
        fixture.classes[5].unit_class = crate::air_dispatch::AIRPLANE;
        let tech = crate::techs::Tech { id: 1030, file_order: 9, ..Default::default() };
        let at = fixture.techs.partition_point(|t| t.id < tech.id);
        fixture.techs.insert(at, tech);
        let mut chunk = Vec::new();
        words(&mut chunk, &[2, 2, 1]);
        player(&mut chunk, 0, (0, &[]), [0; 7]);
        let mut units = Vec::new();
        complex_unit(&mut units, (1, (5, 6), 1 << 24 | 5), [5.5, 6.5]);
        player(&mut chunk, 1, (1, &units), [0; 7]);
        let mut world = fixture.world(1);
        load(&mut world, &chunk, None, None).unwrap();
        let spots = [(4, 8.5, 8.5), (2, 8.5, 4.5), (3, 5.5, 9.5), (5, 9.5, 5.5)];
        let made = spots.map(|(class, x, y)| world.spawn(1, class, x, y, None).unwrap());
        let plane = world.index_of(made[3]).unwrap();
        world.unit_mut(plane).airport = Some(made[0]);
        assert!(world.grant(1, 1030), "researched in play");
        let (mut scratch, mut out) = (std::vec![0; 16384], std::vec![0; 16384]);
        let saved = save_players(&world, &chunk, &mut scratch, &mut out).unwrap();
        assert_eq!((saved.added, saved.unwritten), (4, 0));
        out.truncate(saved.length as usize);
        let before = kept(&world);
        let mut again = fixture.world(1);
        let loaded = load(&mut again, &out, None, None).unwrap();
        assert_eq!((loaded.placed, loaded.refused), (5, 0), "{loaded:?}");
        let mut after = kept(&again);
        after.1.sort_by_key(|unit| unit.0);
        assert_eq!(after.1, before.1, "every unit where it stood");
        assert_eq!(again.unit(made[3]).unwrap().airport, Some(made[0]), "its airport");
        let position = again.techs().iter().position(|t| t.id == 1030).unwrap();
        assert!(again.researched(1, u16::try_from(position).unwrap()), "the tech");
    }

    /// A game on a random map starts from a file with no units, so everything saved is added: with
    /// an arrow in the air there is an entry that is no unit's, which the count of entries once
    /// left out, ending the game at its first automatic save. The arrow loads back.
    #[test]
    fn an_arrow_in_the_air_is_saved_over_a_file_with_no_units() {
        let mut fixture = Fixture::new();
        fixture.players = 3;
        fixture.classes[1].unit_class = 5;
        fixture.classes[1].range = 4.0;
        fixture.classes[1].projectile = 3;
        fixture.classes[3].acceleration = 2.0;
        fixture.classes[3].unit_class = 9;
        let mut chunk = Vec::new();
        words(&mut chunk, &[3, 3, 1]);
        (0..3).for_each(|slot| player(&mut chunk, slot, (0, &[]), [0; 7]));
        let mut world = fixture.world(7);
        let archer = world.spawn(1, 1, 3.5, 6.5, None).unwrap();
        let target = world.spawn(2, 1, 7.5, 6.5, None).unwrap();
        world.set_war(1, 2, true);
        world.strike(world.index_of(archer).unwrap(), world.index_of(target).unwrap());
        assert_eq!(world.projectile_ids().count(), 1, "an arrow in the air");
        let (mut scratch, mut out) = (std::vec![0; 16384], std::vec![0; 16384]);
        let saved = save_players(&world, &chunk, &mut scratch, &mut out).unwrap();
        assert_eq!((saved.added, saved.updated, saved.removed, saved.unwritten), (3, 2, 0, 0));
        out.truncate(saved.length as usize);
        let arrow = world.projectile_ids().next().unwrap();
        // Written from the world alone, launched here or loaded, it has one entry: with two the
        // original flies two of it.
        let listed_once = |world: &World<'_>| {
            let identity =
                crate::save_player::Identity { name: b"", color: [0.0; 3], civilization_name: b"" };
            let shown = crate::save_player::Presentation::INITIAL;
            let seats = [crate::save_players::Seat { identity, shown }; 3];
            let (mut room, mut whole) = (std::vec![0; 1 << 16], std::vec![0; 1 << 16]);
            let length = world.write_players(None, (&seats, 1), &mut room, &mut whole).unwrap();
            let read = scenario::players_fields::read(&whole[..length as usize]).unwrap();
            let mut ids = Vec::new();
            for player in read.players.iter() {
                for bucket in player.player.roster.buckets.iter() {
                    ids.extend(bucket.iter().map(|unit| unit.rts.unit_id));
                }
            }
            assert_eq!(ids.iter().filter(|id| **id == arrow).count(), 1, "the arrow once");
            assert_eq!(ids.len(), 3, "it and the two units");
        };
        listed_once(&world);
        let mut again = fixture.world(7);
        load(&mut again, &out, None, None).unwrap();
        assert!(again.projectile_ids().eq([arrow]), "the arrow flies on");
        assert!(again.unit(archer).is_some() && again.unit(target).is_some(), "both units");
        listed_once(&again);
        // Its target out of hit points is saved as none, so the arrow hangs once loaded; saved
        // so, in Idle with no goal, it hangs on through every load after.
        let struck = again.index_of(target).unwrap();
        again.unit_mut(struck).hit_points = 0;
        let hangs = |world: &World<'_>| {
            let left: Vec<_> = world.remains().iter().map(|r| (r.id, r.action)).collect();
            assert_eq!(left, [(arrow, crate::remains::HANGING)], "hanging");
        };
        let mut bytes = std::vec![0; 16384];
        let mut length = save_players(&again, &chunk, &mut scratch, &mut bytes).unwrap().length;
        let mut first = None;
        for _ in 0..2 {
            let mut loaded = fixture.world(7);
            load(&mut loaded, &bytes[..length as usize], None, None).unwrap();
            hangs(&loaded);
            let held = loaded.remains()[0];
            assert_eq!(*first.get_or_insert(held), held, "the same through every load");
            let mut next = std::vec![0; 16384];
            length = save_players(&loaded, &chunk, &mut scratch, &mut next).unwrap().length;
            bytes = next;
        }
    }

    /// An arrow whose archer has left the world is saved with his id all the same, as the
    /// original's counted reference writes it (005e6c29), and is stranded once loaded (005e6024,
    /// 00557585), its launcher not in the file. Saved with none, as the port did until version
    /// 345, it flew on in NeoEE and closed it at the first wall it passed (0061f9f9).
    #[test]
    fn a_shot_whose_launcher_is_gone_is_saved_with_its_id() {
        let mut fixture = Fixture::new();
        fixture.players = 3;
        fixture.classes[1].unit_class = 5;
        fixture.classes[1].range = 4.0;
        fixture.classes[1].projectile = 3;
        fixture.classes[3].acceleration = 2.0;
        fixture.classes[3].unit_class = 9;
        let mut chunk = Vec::new();
        words(&mut chunk, &[3, 3, 1]);
        (0..3).for_each(|slot| player(&mut chunk, slot, (0, &[]), [0; 7]));
        let mut world = fixture.world(7);
        let archer = world.spawn(1, 1, 3.5, 6.5, None).unwrap();
        let target = world.spawn(2, 1, 7.5, 6.5, None).unwrap();
        world.set_war(1, 2, true);
        world.strike(world.index_of(archer).unwrap(), world.index_of(target).unwrap());
        let arrow = world.projectile_ids().next().unwrap();
        assert_eq!(world.reference_written(archer), archer, "while he stands");
        let save = |world: &World<'_>| {
            let (mut scratch, mut out) = (std::vec![0; 16384], std::vec![0; 16384]);
            let saved = save_players(world, &chunk, &mut scratch, &mut out).unwrap();
            out.truncate(saved.length as usize);
            out
        };
        let entry_of = |world: &World<'_>| {
            let mut entry = std::vec![0; 1024];
            let length = world.projectile_entry(arrow, &mut entry).unwrap().unwrap();
            entry.truncate(length as usize);
            entry
        };
        let entry = entry_of(&world);
        let gone = world.index_of(archer).unwrap();
        let gone = world.unit_mut(gone);
        (gone.alive, gone.deleted) = (false, true);
        assert_eq!(entry_of(&world), entry, "his id still, though he is gone");
        let out = save(&world);
        let mut stranded = fixture.world(7);
        load(&mut stranded, &out, None, None).unwrap();
        let left: Vec<_> = stranded.remains().iter().map(|r| (r.id, r.hit_points)).collect();
        assert_eq!(left, [(arrow, 0)], "killed: its launcher is not in the file");
        stranded.step();
        assert_eq!(stranded.projectile_ids().count(), 0, "gone with the first tick");
    }

    /// A unit whose reference (`+0x1e0`) died in play loads back: the record lets the
    /// reference go as the original does, where one that names a unit the file lacks strands
    /// its unit, dead as the game loads (`kill_stranded`).
    #[test]
    fn a_reference_that_died_is_let_go() {
        let mut fixture = Fixture::new();
        let mut chunk = Vec::new();
        words(&mut chunk, &[2, 2, 1]);
        player(&mut chunk, 0, (0, &[]), [0; 7]);
        let (fighter, named) = (1 << 24 | 5, 1 << 24 | 6);
        let mut units = Vec::new();
        let links = (&[][..], 0, named);
        complex_unit_linked(&mut units, (1, (5, 6), fighter), [5.5, 6.5], None, links);
        unit(&mut units, (8, 4), named, 1.0);
        player(&mut chunk, 1, (2, &units), [0; 7]);
        let mut world = fixture.world(1);
        assert_eq!(load(&mut world, &chunk, None, None).unwrap().stranded, 0);
        let gone = world.index_of(named).unwrap();
        let gone = world.unit_mut(gone);
        (gone.alive, gone.deleted) = (false, true);
        let (mut scratch, mut out) = (std::vec![0; 16384], std::vec![0; 16384]);
        let saved = save_players(&world, &chunk, &mut scratch, &mut out).unwrap();
        out.truncate(saved.length as usize);
        let mut again = fixture.world(1);
        let loaded = load(&mut again, &out, None, None).unwrap();
        assert_eq!((loaded.placed, loaded.stranded), (1, 0), "{loaded:?}");
        assert!(again.unit(fighter).is_some_and(|u| u.alive), "the fighter lives");
    }

    /// A clock 1 ms short of a whole step counts the steps before it, however far in the game:
    /// 19,660,874 ms is 262,144.987 steps of 75 ms, whose `f32` quotient rounds up to 262,145.
    #[test]
    fn a_clock_short_of_a_step_counts_the_one_before() {
        assert_eq!(tick_at(&physics(19_660_874.0), 75.0), Some(262_144));
        assert_eq!(tick_at(&physics(19_660_875.0), 75.0), Some(262_145));
        assert_eq!(tick_at(&physics(90_000.0), 75.0), Some(1200));
    }

    /// A clock that is exactly some number of `f32` sums of the step is that many ticks, even
    /// past 2^24 ms, where the sums no longer add the step exactly (`Clock::advance`).
    #[test]
    fn a_clock_of_summed_steps_counts_its_sums() {
        let step = rts_engine::time::Step::new(20, 1.5);
        let mut clock = rts_engine::time::Clock::at(0.0);
        for _ in 0..300_000 {
            clock.advance(&step);
        }
        let summed = physics(clock.milliseconds());
        assert_eq!(tick_at(&summed, step.milliseconds), Some(300_000));
        assert_ne!(clock.milliseconds(), 300_000.0 * step.milliseconds, "the sums drifted");
    }

    fn physics(game_milliseconds: f32) -> Physics {
        Physics {
            random_state: 0,
            interval_milliseconds: 22,
            rate: 44,
            ticks_run: 0,
            owed_ticks: 0,
            physics_tick: 0,
            ticks_per_game_second: 44.0 / 1.5,
            milliseconds_per_tick: 1500.0 / 44.0,
            game_milliseconds,
            area_beat_milliseconds: 0.0,
            civilization_timer: [1, 0, 0],
            ended: false,
            communications: [0; 8],
        }
    }

    /// A file's clock, units, players and settings arrive in the world: the clock in whole
    /// 50 ms ticks, each unit with its id and its share of the class's hit points, the held one
    /// off the map, the stockpile and stances, and the world chunk's limit and wonders.
    #[test]
    fn a_saved_game_loads_into_a_world() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(1);
        let chunk = world_chunk();
        let settings = scenario::world::read(&chunk, (0, 231)).unwrap();
        let loaded =
            load(&mut world, &players_chunk(), Some(&physics(1234.5)), Some(&settings)).unwrap();
        let restored = crate::restore::Restored { units: 2, ..Default::default() };
        let expected = Loaded {
            tick: 16,
            placed: 1,
            held: 1,
            random_resumed: true,
            restored,
            ..Loaded::default()
        };
        assert_eq!(loaded, expected);
        assert_eq!(world.tick(), 16, "1234.5 ms in 75 ms steps: the file runs at speed 1.5");
        assert_eq!(world.now_milliseconds(), 1234, "the clock itself resumes exactly");
        let fighter = world.unit(1 << 24 | 5).unwrap();
        assert_eq!((fighter.hit_points, fighter.held), (25, false));
        assert_eq!((fighter.x, fighter.y), (5.5, 6.5));
        assert!(world.unit(1 << 24 | 9).unwrap().held);
        assert_eq!(world.player(1).unwrap().stockpile, [0, 0, 10, 20, 30, 40, 50]);
        assert!(world.at_war(1, 0));
        assert_eq!(world.population_cap(1), Some(120));
        world.step();
        assert_eq!(world.tick(), 17, "the clock runs on from the file's time");
        assert_eq!(world.now_milliseconds(), 1309, "one 75 ms step on");
    }

    /// A unit saved off the map at no hit points is dead there: it has none, counts in neither
    /// the population nor what keeps its player in, lies in Dying however long the game goes on,
    /// and is written back as it was. It loaded alive with one hit point.
    #[test]
    fn a_unit_dead_off_the_map_stays_dead_in_a_loaded_game() {
        let mut fixture = Fixture::new();
        fixture.classes[1].population = 1;
        let mut bytes = Vec::new();
        words(&mut bytes, &[2, 2, 1]);
        player(&mut bytes, 0, (0, &[]), [0; 7]);
        let mut units = Vec::new();
        unit(&mut units, (5, 6), 1 << 24 | 5, 0.5);
        unit(&mut units, (OFF_MAP, OFF_MAP), 1 << 24 | 9, 0.0);
        player(&mut bytes, 1, (2, &units), [0; 7]);
        let mut world = fixture.world(1);
        let loaded = load(&mut world, &bytes, Some(&physics(1234.5)), None).unwrap();
        assert_eq!((loaded.placed, loaded.held), (1, 1));
        world.convert_loaded_ratios(&bytes).unwrap();
        let dead = |world: &World<'_>| {
            let unit = world.unit(1 << 24 | 9).expect("in its list");
            (unit.alive, unit.held, unit.hit_points, unit.action)
        };
        let expected = (false, true, 0, crate::death::DYING);
        assert_eq!(dead(&world), expected);
        assert_eq!(world.population_used(1), 1, "the living one's alone");
        world.recount_keepers();
        let kept = world.keepers();
        (0..200).for_each(|_| world.step());
        assert_eq!(dead(&world), expected, "no body off the map rots");
        assert_eq!(world.keepers(), kept, "it was never counted");
        let (mut scratch, mut out) = (std::vec![0; 8192], std::vec![0; 8192]);
        let saved = save_players(&world, &bytes, &mut scratch, &mut out).unwrap();
        out.truncate(saved.length as usize);
        let mut again = fixture.world(1);
        load(&mut again, &out, None, None).unwrap();
        assert_eq!(dead(&again), expected, "written as it was");
    }

    /// A unit last seen at more hit points than its class has, as the editor leaves one whose class
    /// lost some since it was placed, is loaded so (`ConvertLoadedRatios` 005e5e7a takes a ratio
    /// above 1 like any other), in a scenario and in a saved game: it takes itself for hit at its
    /// first update and not after it. The hit points themselves are the class's.
    #[test]
    fn a_unit_last_seen_at_more_than_its_maximum_is_loaded_so() {
        let id = 1 << 24 | 7;
        for clock in [None, Some(physics(1234.5))] {
            let mut fixture = Fixture::new();
            let maximum = fixture.classes[1].hit_points;
            let mut units = Vec::new();
            complex_unit_linked(&mut units, (1, (5, 5), id), [5.5, 5.5], None, (&[], 0, 0));
            let mut bytes = Vec::new();
            words(&mut bytes, &[2, 2, 1]);
            player(&mut bytes, 0, (0, &[]), [0; 7]);
            player(&mut bytes, 1, (1, &units), [0; 7]);
            let mut world = fixture.world(1);
            load(&mut world, &bytes, clock.as_ref(), None).unwrap();
            let index = world.index_of(id).unwrap();
            let unit = world.unit_mut(index);
            (unit.hit_points, unit.seen_hit_points) = (maximum, maximum * 2 - 1);
            let (mut scratch, mut out) = (std::vec![0; 8192], std::vec![0; 8192]);
            let saved = save_players(&world, &bytes, &mut scratch, &mut out).unwrap();
            out.truncate(saved.length as usize);
            let mut again = fixture.world(1);
            load(&mut again, &out, clock.as_ref(), None).unwrap();
            again.convert_loaded_ratios(&out).unwrap();
            let unit = *again.unit(id).unwrap();
            assert_eq!((unit.hit_points, unit.seen_hit_points), (maximum, maximum * 2 - 1));
            again.step();
            let unit = *again.unit(id).unwrap();
            assert_eq!(unit.seen_hit_points, unit.hit_points, "seen as it is from its update on");
        }
    }

    /// A unit saved at exactly 0 hit points stands or lies by its record's action, which a load
    /// gives back whatever the hit points (005e191d) and only a kill turns to the death family's
    /// (005ed43f): a gate closed (15001) stands, and one Dying (6000) is a body; so is a soldier
    /// in Idle, unless it was made a copy (`+0x343`) and left with none (006163f3).
    #[test]
    fn one_saved_at_no_hit_points_stands_unless_it_was_killed() {
        const HOLDER: u32 = 0x5a5a_5a5a;
        let dying = u32::from(crate::death::DYING);
        let idle = u32::from(crate::behavior::action::IDLE);
        let cases = [(5u32, 15001, false, true), (5, dying, false, false)];
        let soldiers = [(1, idle, false, false), (1, idle, true, true), (1, dying, true, false)];
        for (class, action, copied, stands) in cases.into_iter().chain(soldiers) {
            let mut fixture = Fixture::new();
            let unit_class = crate::behavior::gates::GATE_CLASS;
            let gate = crate::classes::Class { unit_class, tile_size: 1, ..fixture.classes[4] };
            fixture.classes.push(gate);
            assert_eq!(fixture.classes.len(), 6, "the gate is class 5");
            fixture.classes[1].population = 2;
            let id = 1 << 24 | 7;
            let mut units = Vec::new();
            let links = (&[][..], HOLDER, 0);
            complex_unit_linked(&mut units, (class, (5, 5), id), [5.5, 5.5], None, links);
            // The hit points' share after the class, two flags, tile, id, three flags and type.
            units[25..29].copy_from_slice(&0.0f32.to_le_bytes());
            let holder = HOLDER.to_le_bytes();
            let at = units.windows(4).position(|w| w == holder).unwrap() + 4;
            units[at..at + 4].copy_from_slice(&action.to_le_bytes());
            // Step 12's 75 bytes, then a list and 24 bytes; the copy's byte is after its float.
            let end = units.len();
            units[end - 24 - 4 - 75 + 4] = u8::from(copied);
            let mut bytes = Vec::new();
            words(&mut bytes, &[2, 2, 1]);
            player(&mut bytes, 0, (0, &[]), [0; 7]);
            player(&mut bytes, 1, (1, &units), [0; 7]);
            let mut finished = 0;
            let mut find = |unit: SavedUnit| finished = unit.finished_at.unwrap() as usize;
            scenario::players::read(&bytes, &mut |_| {}, &mut find).unwrap();
            bytes[finished] = 1;
            let mut read = None;
            scenario::players::read(&bytes, &mut |_| {}, &mut |unit| read = Some(unit)).unwrap();
            let read = read.unwrap();
            assert_eq!((read.hit_points, read.action), (0.0, Some(action)), "as patched");
            assert_eq!((read.copied, read.finished), (copied, Some(true)), "as patched");
            let mut world = fixture.world(1);
            load(&mut world, &bytes, Some(&physics(1234.5)), None).unwrap();
            world.convert_loaded_ratios(&bytes).unwrap();
            let unit = *world.unit(id).unwrap();
            let case = (class, action, copied);
            assert_eq!(
                (unit.alive, unit.spent(), unit.hit_points),
                (stands, stands, 0),
                "{case:?}"
            );
            // The count after a load asks for hit points (005554fb), and nothing adds the
            // standing one later; the port's own save keeps it so.
            for ticks in [0, 1, 3] {
                (0..ticks).for_each(|_| world.step());
                assert_eq!(world.population_used(1), 0, "after {ticks} ticks, {case:?}");
                let mut own = std::vec![0u8; 1 << 22];
                let length = crate::save::save(&world, &mut own).unwrap() as usize;
                world.population_apart = [0; crate::world::PLAYER_COUNT_MAX];
                crate::save::load(&mut world, &own[..length]).unwrap();
            }
            // One made after the load counts, and counts on when it is left with none in play.
            let next = world.spawn(1, 1, 7.5, 7.5, None).unwrap();
            assert_eq!(world.population_used(1), 2, "the new one alone, {case:?}");
            let at = world.index_of(next).unwrap();
            let unit = world.unit_mut(at);
            (unit.hit_points, unit.copied) = (0, true);
            assert_eq!(world.population_used(1), 2, "at none in play, {case:?}");
            assert!(world.strand(next), "deleted, and no kill tells its player");
            assert_eq!(world.population_used(1), 2, "so it stays counted, {case:?}");
            world.recount_population();
            assert_eq!(world.population_used(1), 0, "read back, {case:?}");
            assert_eq!(world.unit(id).unwrap().spent(), stands, "after a tick, {case:?}");
            // And the original's form of it is read back as it stands or lies.
            let (mut scratch, mut out) = (std::vec![0; 8192], std::vec![0; 8192]);
            let saved = save_players(&world, &bytes, &mut scratch, &mut out).unwrap();
            out.truncate(saved.length as usize);
            let mut again = fixture.world(1);
            load(&mut again, &out, None, None).unwrap();
            again.convert_loaded_ratios(&out).unwrap();
            let same = again.unit(id).is_some_and(crate::units::Unit::spent);
            assert_eq!(same, stands, "in the original's save, {case:?}");
        }
    }

    /// A unit killed at once is in Dead (6003) and queued for delete until a physics tick ends,
    /// and a file saved before that holds it so: its entry with no hit points and the flag
    /// `+0x28` set. The load queues it again (`EEPlayer::RestoreUnit` 00558daf), so the unit is on
    /// the complex-unit list, its tile in the first checksum, and goes as the first tick ends
    /// (`EEPlayer::DeleteQueuedUnits` 0055f947). The port counted it out from the load on, which
    /// parted a friend's automatic save at tick 0, and its own save left it out.
    #[test]
    fn a_unit_queued_for_delete_is_loaded_and_goes_as_the_first_tick_ends() {
        let mut fixture = Fixture::new();
        let bytes = standing_chunk();
        let mut world = fixture.world(1);
        load(&mut world, &bytes, Some(&physics(1234.5)), None).unwrap();
        let id = 1 << 24 | 5;
        let index = world.index_of(id).unwrap();
        let sum = |world: &World<'_>| {
            world
                .units()
                .iter()
                .filter_map(|u| world.original_unit_term(u))
                .fold(0, u32::wrapping_add)
        };
        let whole = sum(&world);
        let hit_points = world.unit(id).unwrap().hit_points;
        world.remove_as(index, crate::units::Killed::Gone);
        assert_eq!(world.unit(id).unwrap().action, crate::death::DEAD, "killed at once");
        let killed = whole.wrapping_sub(hit_points);
        assert_eq!(sum(&world), killed, "its tile still counts");
        let (mut scratch, mut out) = (std::vec![0; 16384], std::vec![0; 16384]);
        let saved = save_players(&world, &bytes, &mut scratch, &mut out).unwrap();
        out.truncate(saved.length as usize);
        let read = scenario::players_fields::read(&out).unwrap();
        let mut flagged = 0;
        for player in read.players.iter() {
            for bucket in player.player.roster.buckets.iter() {
                for unit in bucket.iter().filter(|u| u.rts.flag_28 != 0) {
                    assert_eq!((unit.rts.unit_id, unit.unit.hit_points), (id, 0.0));
                    let record = unit.complex_unit.expect("a complex unit's record");
                    assert_eq!(record.word_1dc_before, u32::from(crate::death::DEAD));
                    flagged += 1;
                }
            }
        }
        assert_eq!(flagged, 1, "the killed one alone is queued");
        let mut again = fixture.world(1);
        load(&mut again, &out, Some(&physics(1234.5)), None).unwrap();
        let dead = *again.unit(id).expect("on its player's list");
        assert_eq!((dead.alive, dead.hit_points, dead.action), (false, 0, crate::death::DEAD));
        assert_eq!(sum(&again), killed, "and in the first checksum");
        again.step();
        assert!(again.index_of(id).is_none_or(|at| again.units()[at as usize].deleted), "gone");
        assert_eq!(sum(&again), killed - 11, "its tile (5, 6) with it");
    }

    /// Every unit whose patrol did not resolve patrols its town once the game is set up
    /// (`CreatePatrolGroupsForUnits_0055c631`), however many: three hundred soldiers near a town
    /// of two Town Centers, each patrolling from a point the file lacks. They are more than the
    /// world's first table of units holds: it takes the larger one it was lent, and with none the
    /// file is refused.
    #[test]
    fn three_hundred_lost_patrols_patrol_their_town() {
        use scenario::persist::{Field as _, List, measure};
        use scenario::players_fields::{self as fields, GoalFields};
        let point = usize::from(crate::start::PATH_POINT);
        let tweak = |fixture: &mut Fixture| {
            fixture.keep_larger(512);
            fixture.classes.resize(point + 1, crate::classes::Class::default());
            (fixture.classes[point].present, fixture.classes[point].hit_points) = (true, 1);
            fixture.classes[4].unit_class = 2;
        };
        let patrol = GoalFields::Patrol { first: u32::MAX, second: 1 << 24 | 9999, flag: 0 };
        let goal =
            fields::Goal { kind: patrol.kind(), base: fields::GoalBase::blank(), fields: patrol };
        let mut goal_bytes = std::vec![0u8; measure(&goal).unwrap() as usize];
        let _: List<'_, fields::Goal<'_>> = List::encode(&[goal], &mut goal_bytes).unwrap();
        let mut units = Vec::new();
        for (serial, x) in [(1, 5), (2, 11)] {
            let at = [f32::from(u8::try_from(x).unwrap()) + 0.5, 5.5];
            complex_unit(&mut units, (4, (x - 1, 4), 1 << 24 | serial), at);
        }
        for serial in 3..303u32 {
            let spec = (1, (6, 7), 1 << 24 | serial);
            complex_unit_with(&mut units, spec, [6.5, 7.5], Some(&goal_bytes));
        }
        let mut chunk = Vec::new();
        words(&mut chunk, &[2, 2, 1]);
        player(&mut chunk, 0, (0, &[]), [0; 7]);
        player(&mut chunk, 1, (302, &units), [0; 7]);
        crate::behavior::tests::with_script_and(0, tweak, |world| {
            let restored = load(world, &chunk, None, None).unwrap().restored;
            assert_eq!(restored.unresolved_patrols, 300, "all listed");
            assert_eq!(restored.town_patrols, 300, "and each given its town's");
        });
        crate::behavior::tests::with_script_and(
            0,
            |_| (),
            |world| {
                let refused = load(world, &chunk, None, None).err();
                assert_eq!(refused, Some(LoadError::Players(scenario::Error::TooLarge)));
            },
        );
    }

    /// The patrol the set-up gives finds its way round what stands on the map: a soldier whose
    /// saved patrol did not resolve goes to the point under its own Town Center, whose tile is
    /// closed, so its path ends beside it (NeoEE's wolf 01000086 of a five computer autosave;
    /// the port's searched a map with nothing on it yet, and walked at the building).
    #[test]
    fn a_patrol_given_at_the_set_up_goes_round_the_buildings() {
        use scenario::persist::{Field as _, List, measure};
        use scenario::players_fields::{self as fields, GoalFields};
        let point = usize::from(crate::start::PATH_POINT);
        let tweak = |fixture: &mut Fixture| {
            fixture.classes.resize(point + 1, crate::classes::Class::default());
            (fixture.classes[point].present, fixture.classes[point].hit_points) = (true, 1);
            (fixture.classes[4].unit_class, fixture.classes[4].blocks) = (2, true);
        };
        let patrol = GoalFields::Patrol { first: u32::MAX, second: 1 << 24 | 9999, flag: 0 };
        let goal =
            fields::Goal { kind: patrol.kind(), base: fields::GoalBase::blank(), fields: patrol };
        let mut goal_bytes = std::vec![0u8; measure(&goal).unwrap() as usize];
        let _: List<'_, fields::Goal<'_>> = List::encode(&[goal], &mut goal_bytes).unwrap();
        let mut units = Vec::new();
        for (serial, x) in [(1, 5), (2, 11)] {
            let at = [f32::from(u8::try_from(x).unwrap()) + 0.5, 5.5];
            complex_unit(&mut units, (4, (x - 1, 4), 1 << 24 | serial), at);
        }
        complex_unit_with(&mut units, (1, (6, 7), 1 << 24 | 3), [6.5, 7.5], Some(&goal_bytes));
        let mut chunk = Vec::new();
        words(&mut chunk, &[2, 2, 1]);
        player(&mut chunk, 0, (0, &[]), [0; 7]);
        player(&mut chunk, 1, (3, &units), [0; 7]);
        crate::behavior::tests::with_script_and(0, tweak, |world| {
            let restored = load(world, &chunk, None, None).unwrap().restored;
            assert_eq!(restored.town_patrols, 1, "given its town's patrol");
            for building in [1u32, 2] {
                let (x, y) = world.unit(1 << 24 | building).unwrap().tile();
                assert!(world.map().blocked(x, y, false), "counted before the set-up's searches");
            }
            for _ in 0..3 {
                world.step();
            }
            let soldier = world.unit(1 << 24 | 3).unwrap();
            assert!(soldier.waypoints_left() > 0, "on its way");
            let left = usize::from(soldier.waypoint_next)..usize::from(soldier.waypoint_count);
            for (x, y) in &soldier.waypoints[left] {
                let closed = world.map().blocked(u32::from(*x), u32::from(*y), false);
                assert!(!closed, "beside the building, not on it");
            }
        });
    }

    /// Who shares whose sight is known before the units of a file see (`EEPPlayerHelper::Restore`
    /// 0053efc5 as the file is read, the sight in `CreatePlayers_0052f327`): an enemy's wonder is
    /// counted by each of two allies for itself and for the other (`SeeTile_00559153`), so its
    /// tiles stand at 3 for both (1 explored, then two sights). The port placed the units first and
    /// left them at 2, on every wonder of a friend's saves.
    #[test]
    fn allies_count_an_enemys_wonder_twice_in_a_loaded_game() {
        let mut fixture = Fixture::new();
        fixture.players = 4;
        fixture.classes[4].unit_class = 2;
        fixture.classes[4].line_of_sight = 5.0;
        let wonder = fixture.techs.iter_mut().find(|t| t.id == 9200).expect("class 4's tech");
        wonder.kind = crate::epochs::WONDER_KIND;
        let mut bytes = Vec::new();
        words(&mut bytes, &[4, 4, 1]);
        let mut units = Vec::new();
        complex_unit(&mut units, (4, (4, 3), 3 << 24 | 6), [5.5, 4.5]);
        for index in 0..4 {
            let own: (u32, &[u8]) = if index == 3 { (1, &units) } else { (0, &[]) };
            player(&mut bytes, index, own, [0; 7]);
        }
        let mut world = fixture.world(1);
        load(&mut world, &bytes, Some(&physics(1234.5)), None).unwrap();
        world.set_war(1, 2, false);
        world.set_war(2, 1, false);
        // The blank record is a site still to begin, which sees only once its state is restored,
        // with every stance known: the wonder of the file stands.
        let wonder = world.index_of(3 << 24 | 6).unwrap();
        world.unit_mut(wonder).foundation = false;
        // The blank records hold the sight flag (`+0x466`) clear, and the shared sight below.
        for player in 1..4 {
            world.set_sight(player, true);
        }
        let (mut scratch, mut out) = (std::vec![0; 16384], std::vec![0; 32768]);
        let saved = save_players(&world, &bytes, &mut scratch, &mut out).unwrap();
        out.truncate(saved.length as usize);
        // Everyone shares sight, as a world starts: a flag the file changed would lay the wonder's
        // sight again once its owner starts, after the allies are known.
        for sharer in 1..4 {
            assert_eq!(scenario::players::set_shared_sight(&mut out, sharer, true), Ok(true));
        }
        let mut again = fixture.world(1);
        load(&mut again, &out, Some(&physics(1234.5)), None).unwrap();
        assert_eq!(
            again.unit(3 << 24 | 6).map(|u| (u.class, u.foundation)),
            Some((4, false)),
            "it stands"
        );
        assert!(!again.at_war(1, 2) && !again.at_war(2, 1), "allies as the file says");
        let counter = |player| again.map().visibility(player, 5, 4);
        assert_eq!([counter(1), counter(2)], [3, 3], "its own sight and its ally's");
    }

    /// Whoever had left when the game was saved has no share of the population limit once it is
    /// loaded (`RTSWorld::virtual_1` 0053b728, slot 5 00556a76): of two players, the file's
    /// limit of 120 is shared by both, or is the first's whole when the second is out.
    #[test]
    fn a_player_out_in_the_file_has_no_share_of_the_limit() {
        for (out, share) in [(false, 60), (true, 120)] {
            let mut bytes = Vec::new();
            words(&mut bytes, &[3, 3, 1]);
            player(&mut bytes, 0, (0, &[]), [0; 7]);
            player(&mut bytes, 1, (0, &[]), [0; 7]);
            player_out(&mut bytes, (2, out), (0, &[]), [0; 7]);
            let mut fixture = Fixture::new();
            fixture.players = 3;
            let mut world = fixture.world(1);
            let chunk = world_chunk();
            let settings = scenario::world::read(&chunk, (0, 231)).unwrap();
            load(&mut world, &bytes, Some(&physics(1234.5)), Some(&settings)).unwrap();
            assert_eq!(world.player(2).map(|p| p.resigned), Some(out), "as the file says");
            assert_eq!(world.population_cap(1), Some(share), "out {out}");
        }
    }

    /// Stranded units die as the game starts (`notes/players.md` 9.5). Player 1 has a transport
    /// (class 5, room 2) listing one passenger, and five held fighters: the listed one (kept,
    /// and aboard),
    /// one naming the transport that does not list it, one naming a fighter (no room), one whose
    /// `+0x1e0` names a unit the file lacks (all three killed), and one naming a holder the file
    /// lacks (kept: no holder is found). The killed leave no body and are deleted at the end of
    /// the first tick; two loads agree.
    #[test]
    fn stranded_units_die_at_the_start() {
        let mut fixture = Fixture::new();
        let mut transport = fixture.classes[1];
        transport.transport_capacity = 2;
        fixture.classes.push(transport);
        let id = |serial: u32| 1 << 24 | serial;
        let mut units = Vec::new();
        let off = (OFF_MAP, OFF_MAP);
        complex_unit_linked(&mut units, (5, (5, 5), id(1)), [5.5, 5.5], None, (&[id(2)], 0, 0));
        complex_unit(&mut units, (1, (7, 7), id(7)), [7.5, 7.5]);
        complex_unit_linked(&mut units, (1, off, id(2)), [0.0; 2], None, (&[], id(1), 0));
        complex_unit_linked(&mut units, (1, off, id(3)), [0.0; 2], None, (&[], id(1), 0));
        complex_unit_linked(&mut units, (1, off, id(4)), [0.0; 2], None, (&[], id(7), 0));
        complex_unit_linked(&mut units, (1, off, id(5)), [0.0; 2], None, (&[], 0, id(99)));
        complex_unit_linked(&mut units, (1, off, id(6)), [0.0; 2], None, (&[], id(98), 0));
        let mut chunk = Vec::new();
        words(&mut chunk, &[2, 2, 1]);
        player(&mut chunk, 0, (0, &[]), [0; 7]);
        player(&mut chunk, 1, (7, &units), [0; 7]);
        let mut checksums = Vec::new();
        for _ in 0..2 {
            let mut world = fixture.world(1);
            let loaded = load(&mut world, &chunk, None, None).unwrap();
            assert_eq!((loaded.placed, loaded.held, loaded.stranded), (2, 5, 3));
            let alive = |w: &World<'_>, s: u32| w.unit(id(s)).is_some_and(|u| u.alive);
            assert!([1, 2, 6, 7].iter().all(|s| alive(&world, *s)), "kept");
            assert!([3, 4, 5].iter().all(|s| !alive(&world, *s)), "stranded");
            assert!([3, 4, 5].iter().all(|s| world.unit(id(*s)).unwrap().corpse == 0));
            // The listed passenger is aboard its transport, first in its list
            // (`crate::carried_load`); the unlisted survivor is held with no link.
            assert_eq!(loaded.carried, 1, "one aboard");
            let aboard = *world.unit(id(2)).unwrap();
            let ferry = crate::transport::Ferry::Carried { transport: id(1) };
            assert_eq!((aboard.ferry, aboard.boarded, aboard.x, aboard.y), (ferry, 1, 5.5, 5.5));
            assert_eq!(world.aboard(id(1)).0, 1, "the transport carries it");
            assert_eq!(world.unit(id(6)).unwrap().ferry, crate::transport::Ferry::None);
            world.step();
            assert!(world.unit(id(3)).unwrap().deleted, "deleted after the first tick");
            checksums.push(world.checksum());
        }
        assert_eq!(checksums[0], checksums[1], "deterministic");
    }

    /// A stranded unit dies last of all as a game loads (`KillStrandedUnits` 00557585 at the end
    /// of `EEWorld::SetUpGame` 0052e7c8, after `ReissuePendingPaths_004a3136`): its path search
    /// that waited is asked again first, and the units asked after it are given a way as long as
    /// one more search waiting makes it (`BoundedLocalPathSearch_004a24e1`). Two fighters of one
    /// file wait for a path to its corner; the last, asked first, names a unit the file lacks or
    /// none, and the first sets out alike either way, further than it does alone.
    #[test]
    fn a_stranded_unit_asks_for_its_path_before_it_dies() {
        let id = |serial: u32| 1 << 24 | serial;
        let walks = |other: Option<u32>| {
            let mut units = Vec::new();
            complex_unit(&mut units, (1, (90, 64), id(1)), [90.5, 64.5]);
            if let Some(reference) = other {
                let links = (&[][..], 0, reference);
                complex_unit_linked(&mut units, (1, (64, 90), id(2)), [64.5, 90.5], None, links);
            }
            let mut chunk = Vec::new();
            words(&mut chunk, &[2, 2, 1]);
            player(&mut chunk, 0, (0, &[]), [0; 7]);
            player(&mut chunk, 1, (1 + u32::from(other.is_some()), &units), [0; 7]);
            let mut end = None;
            let wide = |fixture: &mut Fixture| *fixture = Fixture::sized(64);
            crate::behavior::tests::with_script_and(0, wide, |world| {
                let loaded = load(world, &chunk, Some(&physics(1234.5)), None).unwrap();
                let lost = other.is_some_and(|reference| reference != 0);
                assert_eq!(loaded.stranded, u32::from(lost));
                assert_eq!(world.unit(id(2)).is_some_and(|u| !u.alive), lost, "dead once loaded");
                let first = *world.unit(id(1)).unwrap();
                assert!(first.alive && first.waypoints_left() > 0, "on its way");
                end = world.last_tile(&first);
            });
            end
        };
        let (alone, both, stranded) = (walks(None), walks(Some(0)), walks(Some(id(99))));
        assert_ne!(alone, both, "a search waiting takes the next further");
        assert_eq!(stranded, both, "the stranded one asked too");
    }

    /// A passenger's saved goal orders nothing as the file loads: it comes back from the record
    /// (`EEComplexUnit::Restore` 005e191d), where an order would reach the passenger aboard and
    /// enter it anew. The same fighter on the map, in a file at time 0, takes it as its order.
    #[test]
    fn a_passengers_saved_goal_is_no_order() {
        let mut fixture = Fixture::new();
        let mut transport = fixture.classes[1];
        transport.transport_capacity = 2;
        fixture.classes.push(transport);
        let id = |serial: u32| 1 << 24 | serial;
        let attack = goal_bytes(2, &[id(3), u32::MAX, 0, 0], 0);
        let off = (OFF_MAP, OFF_MAP);
        for aboard in [true, false] {
            let mut units = Vec::new();
            let listed = [id(2)];
            let (list, tile, holder): (&[u32], _, _) =
                if aboard { (&listed, off, id(1)) } else { (&[], (7, 5), 0) };
            let goal = Some(attack.as_slice());
            complex_unit_linked(&mut units, (5, (5, 5), id(1)), [5.5, 5.5], None, (list, 0, 0));
            complex_unit_linked(&mut units, (1, tile, id(2)), [7.5, 5.5], goal, (&[], holder, 0));
            complex_unit(&mut units, (1, (7, 7), id(3)), [7.5, 7.5]);
            let mut chunk = Vec::new();
            words(&mut chunk, &[2, 2, 1]);
            player(&mut chunk, 0, (0, &[]), [0; 7]);
            player(&mut chunk, 1, (3, &units), [0; 7]);
            let mut world = fixture.world(1);
            let loaded = load(&mut world, &chunk, None, None).unwrap();
            assert_eq!(loaded.carried, u32::from(aboard));
            let unit = world.unit(id(2)).unwrap();
            assert_eq!(unit.held, aboard);
            assert_eq!(unit.order == crate::units::Order::Idle, aboard, "{:?}", unit.order);
            assert_eq!(unit.group, crate::active_groups::NO_GROUP);
        }
    }

    /// A clock that is negative, not a number or beyond the port's range is refused before the
    /// world changes; so is a players chunk that does not read.
    #[test]
    fn bad_files_leave_the_world_alone() {
        assert_eq!(tick_of(&physics(-1.0)), None);
        assert_eq!(tick_of(&physics(f32::NAN)), None);
        assert_eq!(tick_of(&physics(f32::MAX)), None);
        assert_eq!(tick_of(&physics(49.9)), Some(0));
        let mut fixture = Fixture::new();
        let mut world = fixture.world(1);
        let before = world.checksum();
        let chunk = players_chunk();
        assert_eq!(load(&mut world, &chunk, Some(&physics(-5.0)), None), Err(LoadError::Clock));
        let cut = load(&mut world, &chunk[..chunk.len() - 1], None, None);
        assert_eq!(cut, Err(LoadError::Players(scenario::Error::Truncated)));
        assert_eq!(world.checksum(), before, "nothing changed");
        assert_eq!(world.tick(), 0);
    }

    /// A goal of `kind`: its type byte, the base's 18 bytes, then `own`.
    fn goal_bytes(kind: u8, own: &[u32], tail: usize) -> Vec<u8> {
        let mut bytes = std::vec![kind];
        bytes.extend_from_slice(&[0; 18]);
        words(&mut bytes, own);
        bytes.extend_from_slice(&std::vec![0; tail]);
        bytes
    }

    /// A saved game's goals come back as orders once every unit is placed: a fighter whose
    /// goal is a place walks there, one whose goal is the first fighter attacks it, and a goal
    /// that names a unit the file lacks gives no order. The generator's state is the file's
    /// when it was saved in play, and saving writes it back.
    #[test]
    fn goals_and_the_generator_resume() {
        let mut fixture = Fixture::new();
        let location = [9.5f32, 3.25, 0.0].map(f32::to_bits);
        let walk = goal_bytes(1, &location, 1 + 4 + 3);
        let attack = goal_bytes(2, &[1 << 24 | 5, u32::MAX, 0, 0], 0);
        let lost = goal_bytes(2, &[1 << 24 | 99, u32::MAX, 0, 0], 0);
        let mut bytes = Vec::new();
        words(&mut bytes, &[2, 2, 1]);
        player(&mut bytes, 0, (0, &[]), [0; 7]);
        let mut units = Vec::new();
        complex_unit_with(&mut units, (1, (5, 6), 1 << 24 | 5), [5.5, 6.5], Some(&walk));
        complex_unit_with(&mut units, (1, (8, 6), 1 << 24 | 6), [8.5, 6.5], Some(&attack));
        complex_unit_with(&mut units, (1, (6, 4), 1 << 24 | 7), [6.5, 4.5], Some(&lost));
        player(&mut bytes, 1, (3, &units), [0; 7]);
        let mut saved_physics = physics(5000.0);
        saved_physics.random_state = 0x0bad_cafe;
        let mut world = fixture.world(1);
        let loaded = load(&mut world, &bytes, Some(&saved_physics), None).unwrap();
        assert_eq!((loaded.placed, loaded.resumed, loaded.dropped), (3, 2, 1));
        assert!(loaded.random_resumed);
        assert_eq!(world.random_state(), 0x0bad_cafe, "the file's generator");
        let order = |id: u32| world.unit(id).unwrap().order;
        assert_eq!(order(1 << 24 | 5), crate::units::Order::Move { goal: (9, 3) });
        assert_eq!(order(1 << 24 | 6), crate::units::Order::Attack { target: 1 << 24 | 5 });
        assert_eq!(order(1 << 24 | 7), crate::units::Order::Idle, "no target, no order");
        let mut chunk = physics_chunk();
        save_clock(&world, &mut chunk, (0, 231)).unwrap();
        let written = scenario::physics::read(&chunk, (0, 231)).unwrap();
        assert_eq!(written.random_state, world.random_state(), "saved with the clock");
        // A scenario (time 0) keeps the world's own seed, which only its set-up and start
        // would draw from: with no computer player and no town, nothing draws.
        let mut world = fixture.world(1);
        let seed = world.random_state();
        let loaded = load(&mut world, &bytes, Some(&physics(0.0)), None).unwrap();
        assert!(!loaded.random_resumed);
        assert_eq!(world.random_state(), seed, "nothing drew");
        assert_ne!(world.random_state(), 0, "a scenario's word (0 here) is not the game's");
    }

    /// One herd record (`EEPlayerLoadObjectList_0049e277`, `crate::herd_load`) of animal record
    /// 0 for the world, with `members` and the roaming rectangle `roam`: herd id 7, the next
    /// birth at 5000, due at 2000, a size of 8, a join distance squared of 9 (the record's
    /// replaces it), the stalk check at 7000, the hunt timers 2 and 1.
    fn herd_record(bytes: &mut Vec<u8>, members: &[u32], roam: [i32; 4]) {
        let signed = |v: i32| u32::from_le_bytes(v.to_le_bytes());
        words(bytes, &[0, 0, u32::MAX, u32::MAX]);
        words(bytes, &roam.map(signed));
        bytes.extend_from_slice(&7u16.to_le_bytes());
        words(bytes, &[0]);
        bytes.push(1);
        words(bytes, &[0, 0, 0, 5000, 0, 2000, 0, 9, 8]);
        bytes.extend_from_slice(&0u16.to_le_bytes());
        words(bytes, &[7000, 0, 0, 0, 0, u32::try_from(members.len()).unwrap()]);
        words(bytes, members);
        words(bytes, &[1, 2, 0]);
    }

    /// A file's herds come back as `RestoreAfterLoad` (0049e6df) puts them: two deer of the
    /// world listed in one herd keep the file's order, timers, size and id (the world's last),
    /// take the record's join distance, their tiles as points, the first as leader (a tie on
    /// hit points), and no threat. Its rectangle (0, 0) to (20, 20) is kept while the file
    /// loads; a rectangle under 5 tiles both ways is remade as the points' box widened by the
    /// record's margin (none here).
    #[test]
    fn a_files_herds_are_put_back() {
        let roams = [([0, 0, 20, 20], (0, 0, 20, 20)), ([3, 3, 6, 6], (3, 3, 4, 4))];
        for (roam, expected) in roams {
            let mut fixture = Fixture::new();
            let mut deer = fixture.classes[1];
            deer.family = 0x11;
            fixture.classes.push(deer);
            let class = u32::try_from(fixture.classes.len() - 1).unwrap();
            let record = crate::herds::Animal {
                index: 0,
                object: i32::try_from(class).unwrap(),
                size_minimum: 8,
                size_maximum: 8,
                wander_minimum: 1000,
                wander_maximum: 1000,
                join_distance: 20,
                ..crate::herds::Animal::default()
            };
            let mut storage = std::vec![crate::herds::Herd::EMPTY; crate::herds::HERDS_MAX];
            let records = [record];
            let mut world = fixture.world(1);
            world.set_animals(&records, &mut storage);
            let (a, b) = (5u32, 6u32);
            let mut units = Vec::new();
            unit_of(&mut units, (class, (4, 3), a), 1.0, (0, 0));
            unit_of(&mut units, (class, (3, 4), b), 1.0, (0, 0));
            let mut bytes = Vec::new();
            words(&mut bytes, &[2, 2, 1]);
            player(&mut bytes, 0, (2, &units), [0; 7]);
            // The tail from step 20: the herd, then steps 21 to 26 empty.
            bytes.truncate(bytes.len() - 40);
            words(&mut bytes, &[1]);
            herd_record(&mut bytes, &[b, a], roam);
            words(&mut bytes, &[0; 9]);
            player(&mut bytes, 1, (0, &[]), [0; 7]);
            let loaded = load(&mut world, &bytes, None, None).unwrap();
            assert_eq!(loaded.herds, 1, "one herd");
            let herds = world.herds().all();
            assert_eq!(herds.len(), 1, "the file's herd alone");
            let herd = herds[0];
            let members: Vec<u32> = herd.members().iter().map(|m| m.id).collect();
            assert_eq!(members, [b, a], "the file's order");
            assert_eq!((herd.id, world.herds().last_id), (7, 7), "the file's id");
            assert_eq!((herd.birth_at, herd.due, herd.stalk_at), (5000, 2000, 7000));
            assert_eq!((herd.chase_until, herd.hunt_at, herd.size_maximum), (1, 2, 8));
            assert_eq!(herd.join_squared, 400, "the record's distance squared");
            assert_eq!(herd.points(), &[(3, 4), (4, 3)], "the members' tiles");
            assert_eq!((herd.leader, herd.threat), (b, crate::herds::NO_UNIT));
            assert_eq!((herd.growing, herd.breeds), (0, true));
            assert_eq!(herd.roam, expected, "kept, or remade when small");
        }
    }

    /// An animal the file lists in no herd is in none once the game starts, and nothing is drawn
    /// for it: NeoEE started a scenario with seven such animals with no draw past its computer
    /// players' (`cargo oracle`, 2026-12-23).
    #[test]
    fn a_files_loose_animals_stay_loose() {
        let mut fixture = Fixture::new();
        let mut deer = fixture.classes[1];
        deer.family = 0x11;
        fixture.classes.push(deer);
        let class = u32::try_from(fixture.classes.len() - 1).unwrap();
        let object = i32::try_from(class).unwrap();
        let records = [crate::herds::Animal {
            object,
            size_minimum: 2,
            size_maximum: 8,
            wander_minimum: 1000,
            wander_maximum: 9000,
            ..crate::herds::Animal::default()
        }];
        let mut storage = std::vec![crate::herds::Herd::EMPTY; crate::herds::HERDS_MAX];
        let mut world = fixture.world(1);
        world.set_animals(&records, &mut storage);
        let mut units = Vec::new();
        unit_of(&mut units, (class, (4, 3), 5), 1.0, (0, 0));
        unit_of(&mut units, (class, (3, 4), 6), 1.0, (0, 0));
        let mut bytes = Vec::new();
        words(&mut bytes, &[2, 2, 1]);
        player(&mut bytes, 0, (2, &units), [0; 7]);
        player(&mut bytes, 1, (0, &[]), [0; 7]);
        let before = world.random_state();
        load(&mut world, &bytes, None, None).unwrap();
        let deer = *world.unit(5).unwrap();
        assert!(world.herd_animal(&deer).is_some(), "an animal that could be in a herd");
        assert!(world.herds().all().is_empty(), "no herd is made");
        assert_eq!(world.random_state(), before, "nothing is drawn");
    }

    /// A file's air traffic queues (step 12, `crate::traffic_load`): player 1's first control
    /// lists, for its airport (a fighter standing in for one), a landing then a takeoff; the
    /// two airplanes are queued there in that order, the landing first; the second control is
    /// empty.
    #[test]
    fn a_files_air_traffic_queues_are_put_back() {
        use crate::behavior::airports::traffic;
        let mut fixture = Fixture::new();
        let mut world = fixture.world(1);
        let id = |serial: u32| 1 << 24 | serial;
        let mut units = Vec::new();
        for (serial, x) in [(1, 3), (2, 5), (3, 7)] {
            unit(&mut units, (x, 4), id(serial), 1.0);
        }
        let mut body = Vec::new();
        player(&mut body, 1, (3, &units), [0; 7]);
        // Splice the controls in place of step 12's empty count, right after the stances.
        let mut stances = Vec::new();
        for slot in 0..scenario::players::DIPLOMACY_SLOTS {
            words(&mut stances, &[u32::from(slot != 1)]);
            stances.push(0);
        }
        let at = body.windows(stances.len()).position(|w| w == stances).unwrap() + stances.len();
        let mut controls = Vec::new();
        words(&mut controls, &[2, 1, id(1), 2, id(2), 1, id(3), 0, 0, 0, 0, 0, 0]);
        body.splice(at..at + 4, controls);
        let mut bytes = Vec::new();
        words(&mut bytes, &[2, 2, 1]);
        player(&mut bytes, 0, (0, &[]), [0; 7]);
        bytes.extend_from_slice(&body);
        let loaded = load(&mut world, &bytes, None, None).unwrap();
        assert_eq!(loaded.queued, 2, "two airplanes queued");
        let (landing, takeoff) = (world.unit(id(2)).unwrap(), world.unit(id(3)).unwrap());
        let place = |airplane, queue| crate::air_queues::Place { airport: id(1), airplane, queue };
        let places = [place(id(2), traffic::LANDING), place(id(3), traffic::TAKEOFF)];
        assert_eq!(world.air_queues.all(), places, "the file's order");
        assert_eq!((landing.airport, takeoff.airport), (None, None), "the records name none");
    }

    /// The two words of each control are taken as the file has them (005436d6), though its units
    /// do not make them, as in the campaign's Operation Sea Lion: with 105 of room for airplanes
    /// of 91 an airplane of 14 still starts and one of 15 waits; a size below 0 stays so; the
    /// checksum adds all four (005432d3); and the port's save brings them back.
    #[test]
    fn a_files_air_traffic_words_are_kept() {
        use crate::units::Item;
        let mut fixture = Fixture::new();
        (fixture.classes[2].air_traffic_kind, fixture.classes[2].population) = (1, 14);
        (fixture.classes[4].air_traffic_kind, fixture.classes[4].population) = (1, 15);
        let mut world = fixture.world(1);
        let mut body = Vec::new();
        player(&mut body, 1, (0, &[]), [0; 7]);
        let mut stances = Vec::new();
        for slot in 0..scenario::players::DIPLOMACY_SLOTS {
            words(&mut stances, &[u32::from(slot != 1)]);
            stances.push(0);
        }
        let at = body.windows(stances.len()).position(|w| w == stances).unwrap() + stances.len();
        let mut controls = Vec::new();
        words(&mut controls, &[2, 0, 105, 91, 0, 15, u32::MAX - 7]);
        body.splice(at..at + 4, controls);
        let mut bytes = Vec::new();
        words(&mut bytes, &[2, 2, 1]);
        player(&mut bytes, 0, (0, &[]), [0; 7]);
        bytes.extend_from_slice(&body);
        load(&mut world, &bytes, None, None).unwrap();
        assert_eq!(world.air_traffic_totals(1, 1), (105, 91), "the file's words");
        assert_eq!(world.air_traffic_totals(1, 2), (15, -8), "below 0 too");
        assert_eq!(world.air_traffic_totals(0, 1), (0, 0), "player 0 has none");
        assert!(world.air_room_allows(1, Item::Unit(2)), "14 fits the 14 left");
        assert!(!world.air_room_allows(1, Item::Unit(4)), "15 does not");
        assert_eq!(world.air_traffic_checksum(1), 105 + 91 + 15 - 8, "all four words");
        let mut kept = std::vec![0u8; 1 << 22];
        let length = crate::save::save(&world, &mut kept).unwrap() as usize;
        let mut second = Fixture::new();
        let mut loaded = second.world(3);
        crate::save::load(&mut loaded, &kept[..length]).unwrap();
        assert_eq!(loaded.air_loaded, world.air_loaded, "kept through a save");
        crate::digest::assert_loaded(&loaded, &mut world);
    }

    /// Loads a file whose one herd lists `listed` (serials), over deer of the world with the
    /// serials `deer`, at distinct tiles in a row; returns how many herds came back and the
    /// first herd's members by serial.
    fn load_herd(deer: &[u32], listed: &[u32]) -> (u32, Vec<u32>) {
        let mut fixture = Fixture::new();
        let mut animal = fixture.classes[1];
        animal.family = 0x11;
        fixture.classes.push(animal);
        let class = u32::try_from(fixture.classes.len() - 1).unwrap();
        let record = crate::herds::Animal {
            index: 0,
            object: i32::try_from(class).unwrap(),
            size_minimum: 8,
            size_maximum: 8,
            wander_minimum: 1000,
            wander_maximum: 1000,
            join_distance: 20,
            ..crate::herds::Animal::default()
        };
        let mut storage = std::vec![crate::herds::Herd::EMPTY; crate::herds::HERDS_MAX];
        let records = [record];
        let mut world = fixture.world(1);
        world.set_animals(&records, &mut storage);
        let mut units = Vec::new();
        for (at, serial) in deer.iter().enumerate() {
            let tile = (3 + i32::try_from(at % 6).unwrap(), 3 + i32::try_from(at / 6).unwrap());
            unit_of(&mut units, (class, tile, *serial), 1.0, (0, 0));
        }
        let mut bytes = Vec::new();
        words(&mut bytes, &[2, 2, 1]);
        player(&mut bytes, 0, (u32::try_from(deer.len()).unwrap(), &units), [0; 7]);
        bytes.truncate(bytes.len() - 40);
        words(&mut bytes, &[1]);
        herd_record(&mut bytes, listed, [0, 0, 20, 20]);
        words(&mut bytes, &[0; 9]);
        player(&mut bytes, 1, (0, &[]), [0; 7]);
        let loaded = load(&mut world, &bytes, None, None).unwrap();
        let members =
            world.herds().all().first().map(|h| h.members().iter().map(|m| m.id).collect());
        (loaded.herds, members.unwrap_or_default())
    }

    /// A herd's list is cleaned as `RestoreAfterLoad` (0049e6df) takes it: an id the world
    /// lacks, the none id and a repeat are dropped, keeping the first of each in the file's
    /// order; a herd with nothing left is not made; and eight members, a full herd, are kept
    /// (a file that lists more is refused, `load_room`).
    #[test]
    fn a_files_herd_lists_are_cleaned() {
        let (a, b, c) = (5u32, 6u32, 7u32);
        let (count, members) = load_herd(&[a, b, c], &[c, 99, a, c, u32::MAX, a, b]);
        assert_eq!((count, members), (1, std::vec![c, a, b]), "unknown and repeated ids dropped");
        assert_eq!(load_herd(&[a, b], &[99, 98]).0, 0, "no member, no herd from the file");
        assert_eq!(load_herd(&[a], &[]).0, 0, "an empty list, no herd from the file");
        let deer: Vec<u32> = (10..18).collect();
        assert_eq!(load_herd(&deer, &deer), (1, deer.clone()), "all eight");
    }

    /// Loads a file whose player 1 has airplanes (fighters standing in) with the serials 2 and
    /// 3 and an airport with serial 1, and whose first air traffic control lists `pairs`
    /// (airplane serial, request) for the airport with serial `airport`; returns how many were
    /// queued, and the places taken (airport and airplane by serial, queue).
    fn load_traffic(airport: u32, pairs: &[(u32, u32)]) -> (u32, Vec<(u32, u32, u8)>) {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(1);
        let id = |serial: u32| 1 << 24 | serial;
        let mut units = Vec::new();
        for (serial, x) in [(1, 3), (2, 5), (3, 7)] {
            unit(&mut units, (x, 4), id(serial), 1.0);
        }
        let mut body = Vec::new();
        player(&mut body, 1, (3, &units), [0; 7]);
        let mut stances = Vec::new();
        for slot in 0..scenario::players::DIPLOMACY_SLOTS {
            words(&mut stances, &[u32::from(slot != 1)]);
            stances.push(0);
        }
        let at = body.windows(stances.len()).position(|w| w == stances).unwrap() + stances.len();
        let mut controls = Vec::new();
        words(&mut controls, &[2, 1, id(airport), u32::try_from(pairs.len()).unwrap()]);
        for (airplane, request) in pairs {
            words(&mut controls, &[id(*airplane), *request]);
        }
        words(&mut controls, &[0, 0, 0, 0, 0]);
        body.splice(at..at + 4, controls);
        let mut bytes = Vec::new();
        words(&mut bytes, &[2, 2, 1]);
        player(&mut bytes, 0, (0, &[]), [0; 7]);
        bytes.extend_from_slice(&body);
        let loaded = load(&mut world, &bytes, None, None).unwrap();
        let places = world.air_queues.all().iter();
        let places = places.map(|p| (p.airport & 0xffff, p.airplane & 0xffff, p.queue));
        (loaded.queued, places.collect())
    }

    /// The queues are cleaned as `EEAirTrafficControl::Load` and the port's world allow: a
    /// pair whose airplane is not in the world is skipped; one for an airport the world lacks
    /// queues nothing; any request but 1 is a takeoff; the places follow the file's order.
    #[test]
    fn a_files_air_traffic_is_cleaned() {
        use crate::behavior::airports::traffic;
        let (queued, places) = load_traffic(1, &[(3, 7), (9, 1), (2, 1)]);
        assert_eq!(queued, 2, "the missing airplane is skipped");
        let expected = [(1, 3, traffic::TAKEOFF), (1, 2, traffic::LANDING)];
        assert_eq!(places, expected, "the file's order; any request but 1 takes off");
        let (queued, places) = load_traffic(99, &[(3, 1), (2, 0)]);
        assert_eq!((queued, places.len()), (0, 0), "an airport the world lacks");
        let (queued, _) = load_traffic(1, &[]);
        assert_eq!(queued, 0, "an empty queue");
    }

    /// A transport of `capacity` lists the passengers `listed` (serials of fighters, each
    /// naming it as its holder) in a file; returns, for serials 2 to 4, whether each is alive
    /// and its place aboard (counted from 1, 0 for none).
    fn load_passengers(capacity: u32, listed: &[u32]) -> (u32, [(bool, u32); 3]) {
        let mut fixture = Fixture::new();
        let mut transport = fixture.classes[1];
        transport.transport_capacity = capacity;
        fixture.classes.push(transport);
        let id = |serial: u32| 1 << 24 | serial;
        let off = (OFF_MAP, OFF_MAP);
        let ids: Vec<u32> = listed.iter().map(|s| id(*s)).collect();
        let mut units = Vec::new();
        complex_unit_linked(&mut units, (5, (5, 5), id(1)), [5.5, 5.5], None, (&ids, 0, 0));
        for serial in 2..=4 {
            complex_unit_linked(&mut units, (1, off, id(serial)), [0.0; 2], None, (&[], id(1), 0));
        }
        let mut chunk = Vec::new();
        words(&mut chunk, &[2, 2, 1]);
        player(&mut chunk, 0, (0, &[]), [0; 7]);
        player(&mut chunk, 1, (4, &units), [0; 7]);
        let mut world = fixture.world(1);
        let loaded = load(&mut world, &chunk, None, None).unwrap();
        let state = |serial: u32| {
            let unit = world.unit(id(serial)).unwrap();
            (unit.alive, unit.boarded)
        };
        (loaded.carried, [state(2), state(3), state(4)])
    }

    /// Passengers go aboard in the order their holder lists them, each with its place in that
    /// order (`EEComplexUnit::LoadOccupant` appends), however many the class's capacity says
    /// (the stranding test is the class's room below 1, `+0x54c`, not a count); a holder whose
    /// class has no room strands every passenger, and one the holder does not list is
    /// stranded too.
    #[test]
    fn passengers_board_in_the_holders_order() {
        let (carried, [two, three, four]) = load_passengers(3, &[4, 2, 3]);
        assert_eq!(carried, 3);
        assert_eq!((four, two, three), ((true, 1), (true, 2), (true, 3)), "the list's order");
        let (carried, [two, three, four]) = load_passengers(2, &[2, 3, 4]);
        assert_eq!(carried, 3, "the class has room; the list is the file's");
        assert_eq!((two, three, four), ((true, 1), (true, 2), (true, 3)));
        let (carried, [two, three, four]) = load_passengers(0, &[2, 3, 4]);
        assert_eq!(carried, 0, "a class with no room");
        assert!(!two.0 && !three.0 && !four.0, "all stranded and killed");
        let (carried, [two, three, four]) = load_passengers(3, &[3]);
        assert_eq!(carried, 1);
        assert_eq!(three, (true, 1));
        assert!(!two.0 && !four.0, "unlisted, so stranded");
    }
}
