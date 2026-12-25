//! Defeat and victory: by conquest, by wonders, and by the last team (`notes/players.md` 2,
//! 3 and 10).
//!
//! Each player keeps a count of its units whose class keeps a player in the game (`dbobjects`
//! `keeps_player_alive`: citizens, soldiers, ships, priests and the main buildings, not houses,
//! farms or walls), as they come and go (`EEPlayer + 0xb14`, `crate::keep_alive`). Every physics
//! tick, after the units, `FUN_00531913` decides: with victory allowed (the game's `+0xb96`), a team whose wonders
//! have stood half an hour wins; otherwise a player still in with no such unit is conquered,
//! and the game ends when one team is left and a human is still in, or when no human is in.
//! Resigning takes a player out without a result (`FUN_00530bf8`). Every player out leaves
//! its teams (`crate::teams`), and the game's end gives each player still without a result
//! the end's. From then on a tick only moves the clock and makes its draw, while orders still
//! run: `EEPhysics::EndGame_00545d2a` sets the physics' stop byte (`+0xe6`), which `Update`
//! tests right after the draw. A saved game carries the byte ([`World::resume_end`]).
//!
//! A player going out also ends any cinematic, which the triggers do as they next run
//! ([`World::take_cinematic_end`]). A new result shows a chat line for the other players
//! ([`World::result_line`]); the summary's record is `crate::score`. The campaign's progress,
//! the blinking options button and the host's pause are the app's.

use crate::world::{PLAYER_COUNT_MAX, World};

/// A player's standing, packed in one byte for the checksum and the save.
pub const RESIGNED: u8 = 1;
pub const DEFEATED: u8 = 2;
pub const WON: u8 = 4;
/// The result is defeat (`EEPlayer+0xa30` is 2), beside the shared-sight bit (8).
pub const LOST: u8 = 16;

/// The chat line a new result shows (`EEPlayer::SetGameResult_0055bcea`): titled string 0x7c45,
/// with 0x7c47 for victory or 0x7c46 for defeat, which names the player; a player no person
/// plays is named with a second string beside its name (`"%s (%s)"`, `EEPlayer + 0x48c`)
/// **[gap: which string that is]**. It is shown white, for twice `dbworld` row 25's integer
/// (6500 in the user's install, `DAT_00917bb8 + 0x2cc`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ResultLine {
    pub player: u8,
    pub title: u32,
    pub text: u32,
    /// Whether the name carries the second string: the player is not a person's.
    pub qualified: bool,
}

/// The chat line's title, and its texts for victory and defeat.
pub const RESULT_TITLE: u32 = 0x7c45;
pub const VICTORY_TEXT: u32 = 0x7c47;
pub const DEFEAT_TEXT: u32 = 0x7c46;
/// The `dbworld` row whose integer, doubled, is how long the line shows.
pub const RESULT_LINE_ROW: u32 = 25;

/// The most wonders a game may require (`dbworld` row 77 as NeoEE's data has it, where the
/// base game's is 6). NeoEE's stands for both games, as its population limits do
/// (`crate::set_up`): a base game sends no more than 6, and a NeoEE room may ask for more.
pub const WONDERS_MAX: u8 = 30;
/// How long a player must hold its wonders, in game seconds (`dbworld` row 34: 1800 s).
const WONDER_SECONDS: u32 = 1800;
const _: () = assert!(WONDER_SECONDS * 1000 == 36_000 * 50, "half an hour of 50 ms ticks");

/// The most wonder countdowns the in-game form shows (its "SRMCountdown Clock" labels 01 to 05,
/// form indexes 14 to 18; `FUN_0064fd4e` stops at index 18).
pub const COUNTDOWNS_SHOWN: usize = 5;

/// A team's wonder countdown ([`World::wonder_countdowns`]): the player whose wonder completed
/// the team's count, and the game seconds left until the team wins.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Countdown {
    pub player: u8,
    pub seconds: u32,
}

/// The players the end makes winners, in the order the original lists them, each once.
struct Winners {
    slots: [u8; PLAYER_COUNT_MAX],
    count: u8,
}

impl Winners {
    fn push(&mut self, player: u8) {
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player slot");
        if !self.slots[..usize::from(self.count)].contains(&player) {
            self.slots[usize::from(self.count)] = player;
            self.count += 1;
        }
        assert!(usize::from(self.count) <= PLAYER_COUNT_MAX, "each slot once");
    }
}

impl World<'_> {
    /// Turns victory on or off (the game's "victory allowed", `+0xb96`): whether wonders win
    /// and running out of units defeats a player.
    pub fn set_conquest(&mut self, conquest: bool) {
        assert!(!self.over, "the setting is chosen before the game ends");
        self.conquest = conquest;
        assert_eq!(self.conquest, conquest);
    }

    /// Sets the players in use, the world's slot included (`DAT_009183cc`, a scenario header's
    /// second word), within the world's slots; a count below the world's slot alone keeps
    /// every slot.
    pub fn set_players_in_use(&mut self, players: u32) {
        let slots = self.player_count();
        self.players_in_use =
            u8::try_from(players).ok().filter(|p| (1..=slots).contains(p)).unwrap_or(slots);
        assert!(self.players_in_use >= 1, "the world's slot at least");
        assert!(self.players_in_use <= slots, "within the world's slots");
    }

    /// How many players the game has, the world's slot included (`DAT_009183cc`): a file's
    /// world keeps a slot for each of its sixteen players, whoever plays.
    pub fn players_in_use(&self) -> u8 {
        assert!(self.players_in_use >= 1, "the world's slot at least");
        let in_use = self.players_in_use.min(self.player_count());
        assert!(in_use <= self.player_count(), "within the world's slots");
        in_use
    }

    /// The difficulty `player`'s computer player plays at whatever the game's is: its record's
    /// in the file the game was loaded from, or what a Set AI Variable effect left.
    pub fn computer_level(&self, player: u8) -> Option<crate::computer::Difficulty> {
        assert!(player < self.player_count(), "a player slot");
        let level = self.ai_variables.level(player);
        assert!(player != 0 || level.is_none(), "the world is no computer player");
        level
    }

    /// Sets the slots a file makes computer players (`World::computer_slots`), one bit each.
    pub fn set_computer_kinds(&mut self, kinds: u32) {
        self.computer_kinds = kinds & !1;
        assert_eq!(self.computer_kinds & 1, 0, "the world is no computer player");
        assert!(self.computer_kinds & kinds == self.computer_kinds, "only the file's");
    }

    /// The slots that take computer players, one bit each (`SetUpGame_0052e7c8`, its
    /// per-player restart, and `RestartLoadedGame_0065f4c6` walk players 1 to `DAT_009183cc`
    /// and run the AI of each that has one at `+0x9b4`): the players in use, past the world's
    /// slot, that the file made computer players; every player in use for a world no file
    /// made. Whoever a person plays is the caller's to take out.
    pub fn computer_slots(&self) -> u32 {
        let in_use = u32::from(self.players_in_use.min(self.player_count()));
        let below = if in_use >= 32 { u32::MAX } else { (1u32 << in_use) - 1 };
        let slots = self.computer_kinds & below & !1;
        assert_eq!(slots & 1, 0, "the world is no computer player");
        assert!(slots >> in_use.min(31) == 0 || in_use >= 32, "only players in use");
        slots
    }

    /// Sets the wonders a player must hold for half an hour to win (0 for none), at most the
    /// six the game allows (`dbworld` row 77).
    pub fn set_wonders_needed(&mut self, wonders: u8) {
        assert!(!self.over, "the setting is chosen before the game ends");
        self.wonders_needed = wonders.min(WONDERS_MAX);
        assert!(self.wonders_needed <= WONDERS_MAX, "within the game's limit");
    }

    /// The wonders a player must hold to win (the game's `+0xb88`, `DAT_00918e88`), which the
    /// in-game statistics show (`EEUIFMGGStatistics`).
    pub fn wonders_needed(&self) -> u8 {
        assert!(self.wonders_needed <= WONDERS_MAX, "within the game's limit");
        assert!(!self.over || self.wonders_needed <= WONDERS_MAX, "kept to the end");
        self.wonders_needed
    }

    /// Whether a player went out since the last call, clearing it: the triggers then end any
    /// cinematic playing, as going out does (`EEWorld::MarkPlayerOut_0052e2b7`).
    pub fn take_cinematic_end(&mut self) -> bool {
        let due = self.cinematic_end_due;
        self.cinematic_end_due = false;
        assert!(!self.cinematic_end_due, "taken");
        assert!(
            !due || self.players.iter().any(|p| p.won || p.defeated || p.resigned),
            "someone went out"
        );
        due
    }

    /// A migrated host's slot info named `player` with no slot: the player did not come back
    /// (`EEMMigrationSlotInfo::Execute` 004b9a20), or `player` resigned from the options form
    /// (`EEMResign::Execute` 004bb906, `Action::Concede`). A player not yet out (`+0x467`: the
    /// port's `defeated`, `won` or `resigned`) is marked out and lost: `MarkPlayerOut(0, player)` (0052e2b7) then
    /// its `SetGameResult(2)` (0055bcea). Whether it was marked.
    pub fn mark_out_lost(&mut self, player: u8) -> bool {
        let Some(state) = self.players.get(usize::from(player)) else { return false };
        if player == 0 || !state.present || self.out(player) {
            return false;
        }
        self.conclude(player, 2);
        let state = &self.players[usize::from(player)];
        assert!(state.lost && state.defeated, "out and lost");
        assert!(!state.won, "one result");
        true
    }

    /// Player `player` resigns from the options form (`EEMResign::Execute` 004bb906): one not
    /// yet out is marked out and lost, then everyone else reads that it resigned.
    pub(crate) fn concede(&mut self, player: u8) {
        if self.mark_out_lost(player) {
            let kind = crate::alerts::DiplomacyKind::Resigned;
            self.note_diplomacy((player, player), kind, (0, 0));
            assert!(self.players[usize::from(player)].lost, "lost");
        }
        assert!(player == 0 || self.out(player) || !self.players[usize::from(player)].present);
    }

    /// Whether the game is decided: every player has its result.
    pub fn over(&self) -> bool {
        // The players in use each have their result; the slots past them are nobody's.
        let in_use = &self.players[1..usize::from(self.players_in_use).max(1)];
        assert!(!self.over || in_use.iter().all(|p| !p.present || p.defeated || p.won));
        // One who resigned may have none when a cheat or a trigger ended the game for the rest.
        let settled = |p: &crate::world::Player| !p.present || p.won || p.lost || p.resigned;
        assert!(!self.over || in_use.iter().all(settled));
        self.over
    }

    /// The stop byte of a saved game's physics (`+0xe6`, `EEPhysics::Restore` 0054664b): a game
    /// saved after its end goes on ended. A file that says so while a player is still in is
    /// taken as going on, and the next tick judges it **[port]**.
    pub(crate) fn resume_end(&mut self, ended: bool) {
        let in_use = self.players_in_use.min(self.player_count());
        let all_out = (1..in_use).all(|p| self.player(p).is_none() || self.out(p));
        self.over = ended && all_out;
        assert!(!self.over || ended, "only as the file says");
        assert!(!self.over || all_out, "with nobody left in");
    }

    /// One tick of judgement (`FUN_00531913`): the game is decided or goes on, after any wonder
    /// nothing gained is registered. While a cinematic plays (`DAT_00918ea0`) nothing is decided
    /// (`EEPhysics::Update` 00546c63).
    pub(crate) fn judge(&mut self) {
        self.stamp_wonders();
        if self.over || self.cinematic {
            return;
        }
        let decided = self.decide();
        assert!(decided <= 2, "none, all win, or all lose");
        self.over = decided != 0;
    }

    /// `FUN_00531913`'s decision: 0 while the game goes on, else the result (1 victory, 2 defeat)
    /// every player still without one takes, after the winners named take theirs.
    fn decide(&mut self) -> u8 {
        let allowed = self.conquest;
        // The players in use (`DAT_009183cc`), not every slot the file has room for: a slot
        // nobody plays has no units and would otherwise be conquered at once.
        let count = self.players_in_use.min(self.player_count());
        let mut winners = Winners { slots: [0; PLAYER_COUNT_MAX], count: 0 };
        let mut decided = 0u8;
        if allowed {
            for team in self.teams.all() {
                if self.team_holds_its_wonders(team.mask()) {
                    team.members().for_each(|m| winners.push(m));
                    decided = 2;
                }
            }
        }
        let mut nobody_left = count < 2;
        if decided == 0 && !nobody_left {
            let keepers = self.keepers();
            let mut humans = 0u32;
            for player in 1..count {
                if !self.out(player) {
                    if allowed && keepers[usize::from(player)] < 1 {
                        self.conclude(player, 2);
                    }
                    humans += u32::from(self.is_human(player));
                }
                if self.player_state(player).won {
                    decided = 2;
                }
            }
            // A game no human plays is the port's (its tools play computers alone); the
            // original always has one, so such a game goes on as if watched **[port]**.
            let watched = (1..count).any(|p| self.is_human(p));
            if decided == 0 && humans == 0 && watched {
                nobody_left = true;
            } else if decided == 0 {
                if !allowed || self.teams.len() != 1 {
                    return 0;
                }
                decided = 2;
                self.teams.all()[0].members().for_each(|m| winners.push(m));
            }
        }
        if nobody_left {
            decided = if (1..count).any(|p| self.player_state(p).won) { 2 } else { 1 };
        }
        for &player in &winners.slots[..usize::from(winners.count)] {
            if self.player(player).is_some() && Self::result(self.player_state(player)) == 0 {
                self.conclude(player, 1);
            }
        }
        for player in 1..count {
            if Self::result(self.player_state(player)) == 0 {
                self.conclude(player, decided);
            }
        }
        assert!(decided == 0 || (1..count).all(|p| Self::result(self.player_state(p)) != 0));
        decided
    }

    /// Player `player`'s result (`EEPlayer + 0xa30`): 0 none, 1 victory, 2 defeat.
    pub fn result_of(&self, player: u8) -> u8 {
        let result = Self::result(self.player_state(player));
        assert!(result <= 2, "none, victory or defeat");
        result
    }

    /// The chat line `player`'s result shows on `viewer`'s screen, when it changed from
    /// `before` (`EEPlayer::SetGameResult_0055bcea`): none for the viewer's own result, or when
    /// the result is unchanged or none. The presentation keeps each player's result as it last
    /// saw it and asks after each tick.
    pub fn result_line(&self, player: u8, before: u8, viewer: u8) -> Option<ResultLine> {
        assert!(before <= 2, "none, victory or defeat");
        let now = self.result_of(player);
        let text = match now {
            1 => VICTORY_TEXT,
            2 => DEFEAT_TEXT,
            _ => return None,
        };
        if now == before || player == viewer {
            return None;
        }
        let line =
            ResultLine { player, title: RESULT_TITLE, text, qualified: !self.is_human(player) };
        assert!(line.text == VICTORY_TEXT || line.text == DEFEAT_TEXT);
        Some(line)
    }

    /// A player's result (`EEPlayer+0xa30`): 0 none, 1 victory, 2 defeat.
    fn result(player: &crate::world::Player) -> u8 {
        assert!(!player.won || !player.lost, "one result");
        assert!(!player.won || !player.defeated, "a winner is not beaten");
        if player.won { 1 } else { 2 * u8::from(player.lost) }
    }

    /// Takes `player` out with `result` (`EEWorld::MarkPlayerOut_0052e2b7`, which leaves its
    /// teams, then `EEPlayer::SetGameResult_0055bcea`).
    pub(crate) fn conclude(&mut self, player: u8, result: u8) {
        assert!(result == 1 || result == 2, "victory or defeat");
        self.drop_from_teams(player);
        if World::result(&self.players[usize::from(player)]) != result {
            let kind = crate::alerts::DiplomacyKind::Result;
            self.note_diplomacy((player, player), kind, (0, u32::from(result)));
        }
        // `MarkPlayerOut_0052e2b7` then ends any cinematic (`EEScenarioManager::EndCinematic`
        // 005a18d0, which does nothing when none plays). The triggers end it as they next run,
        // before their clock moves, so its length and every shift are as at this point.
        self.cinematic_end_due = true;
        let state = self.player_state_mut(player);
        state.won = result == 1;
        state.lost = result == 2;
        state.defeated = result == 2;
        assert_eq!(Self::result(state), result, "recorded");
        // A player marked out sees the whole map (`+0x465`), unless the options' `+0x409`
        // (the world's `+0x519`, a scenario's game: `crate::scenario_game`) is set and the call
        // is not forced (its first argument: every caller's is whether the result is a victory).
        if !self.scenario_game || result == 1 {
            self.set_sees_all(player, true);
        }
        // The out time (`+0x7a8`) is the game clock's reading (`DAT_00919774 + 0xd0`).
        let now = self.now_milliseconds();
        self.player_state_mut(player).out_milliseconds = now;
        assert!(self.sees_all(player) || self.scenario_game, "the whole map in sight");
    }

    /// A trigger's victory or defeat for `player` (`EESMEffect::Execute` 005ad29b, player
    /// kinds 0 and 2): `SetGameResult` then `MarkPlayerOut`, as [`World::conclude`] does both,
    /// but the trigger ends the cinematic itself, at the end of its pass, so no end waits
    /// for the triggers' next run.
    pub(crate) fn conclude_by_trigger(&mut self, player: u8, result: u8) {
        assert!(!self.out(player), "only a player still in");
        let due = self.cinematic_end_due;
        self.conclude(player, result);
        self.cinematic_end_due = due;
        assert_eq!(self.result_of(player), result, "decided");
    }

    /// Registers finished unit `index` if it is a wonder not yet listed, as its owner gains it
    /// (`EEPlayer::OnUnitGained` 00555ce7, before anything else it does but the tally):
    /// `RegisterGainedUnit_0055542d` stamps it with the clock, counts it in statistic 16, and
    /// the first of its class its owner holds grants the class's power (`FUN_005564fb`,
    /// `game::wonders`). A wonder is a unit whose class's tech node is of kind 4
    /// (`OnUnitGained` and `ResolveReferences` 005e6024 both ask
    /// `GetTechTreeNode(class+0x4e0)`'s record `+0x48`). Returns whether it was registered.
    pub(crate) fn register_wonder(&mut self, index: u32) -> bool {
        let unit = &self.units[crate::map::index(index)];
        assert!(index < self.unit_count, "a unit of the table");
        if !(unit.alive && !unit.foundation && !unit.wonder_listed && self.is_wonder(unit)) {
            return false;
        }
        let (owner, id) = (unit.owner, unit.id);
        // The game clock (`+0xd0`) as the tick reads it, at least one step.
        let now = self.now_milliseconds().max(self.step_milliseconds().max(1));
        let listed = &mut self.units[crate::map::index(index)];
        (listed.wonder_since, listed.wonder_listed) = (now, true);
        self.raise_statistic(owner, crate::statistics::WONDERS, 1);
        self.wonder_gained(index);
        // With victory allowed, the other players are told (slot 0xd4), which the computer
        // players answer (`computer::wonder_response`).
        if self.post_wonder_notice(id) {
            let _ = self.answer_wonders();
        }
        assert!(now > 0, "a stamp of the running clock");
        true
    }

    /// Registers the wonders that stand finished and that nothing gained: those of a start or a
    /// test that places its units without [`World::gain_finished`]. In play each was registered
    /// as it was gained.
    fn stamp_wonders(&mut self) {
        assert!(crate::map::index(self.unit_count) <= self.units.len(), "a count within the slots");
        let mut registered = 0u32;
        let mut at = 0;
        while let Some(index) = self.marked_from(crate::rosters::Mark::Wonder, at) {
            at = index + 1;
            registered += u32::from(self.register_wonder(index));
        }
        assert!(registered <= self.unit_count, "each unit once");
    }

    /// A loaded file's finished living wonders join their owners' lists as
    /// `EEComplexUnit::ResolveReferences` (005e6024) has them: for a file of version 0xe2 on it
    /// calls `RegisterGainedUnit` (0055542d) with its second argument set, which counts the
    /// wonder by class and grants the first one's power but neither stamps it, lists it nor
    /// raises statistic 16: the file's list (step 26, every finished wonder in the user's
    /// files), stamps (`+0x31c`, 0 in a campaign) and statistics stand. So no notice goes to the
    /// other players either, and a campaign's wonders count their half hour from 0.
    pub(crate) fn register_loaded_wonders(&mut self) {
        assert!(self.recording.loading, "only a file's load registers this way");
        let mut listed = 0u32;
        for index in 0..self.unit_count {
            let unit = self.units[crate::map::index(index)];
            let wonder = self.is_wonder(&unit);
            let finished = unit.alive && !unit.foundation && unit.hit_points > 0;
            if finished && !unit.wonder_listed && wonder {
                self.units[crate::map::index(index)].wonder_listed = true;
                self.wonder_gained(index);
                listed += 1;
            }
        }
        assert!(listed <= self.unit_count, "each unit once");
    }

    /// A team's wonder condition (`EEVCWonder::virtual_1` 0052c5cf over `FUN_0052c3f9`): with
    /// wonders needed (`EEVictoryCondition::HasEnoughWonders` 0052c3a0, the members' wonders
    /// counted together), the N-th earliest of the members' first N wonders each, sorted by
    /// time then player (`SortTimedEntries_0052c65e`), has stood the half hour.
    fn team_holds_its_wonders(&self, team: u32) -> bool {
        let needed = usize::from(self.wonders_needed);
        assert!(needed <= usize::from(WONDERS_MAX), "within the game's limit");
        if needed == 0 {
            return false;
        }
        let now = self.now_milliseconds().max(self.step_milliseconds().max(1));
        // The original's countdown is `1800 - (now - since) / 1000` in game milliseconds, the
        // difference unsigned: a stamp a cinematic's end moved past now wraps and wins at once.
        let elapsed = |since: u32| now.wrapping_sub(since) / 1000;
        let won =
            self.wonders_held(team, needed).is_some_and(|since| elapsed(since) >= WONDER_SECONDS);
        assert!(!won || team != 0, "a team with members wins");
        won
    }

    /// The wonder countdowns the in-game form lists (`FUN_0064fd4e` with victory allowed, the
    /// game's `+0xb96`): for each team in the world's order whose members hold the wonders
    /// needed (`GetWonderVictoryLeader_0052c3f9`), the player of the N-th earliest of the
    /// members' first N wonders each, sorted by time then player, and the game seconds left of
    /// the half hour from it (`1800 - (now - since) / 1000`, the difference unsigned, at least
    /// 0); then sorted by the seconds left, ties in the teams' order (the insertion sort
    /// `FUN_00650717` the list's `std::sort` runs on so few). The first
    /// [`COUNTDOWNS_SHOWN`] are returned with how many there are.
    pub fn wonder_countdowns(&self) -> ([Countdown; COUNTDOWNS_SHOWN], usize) {
        let mut shown = [Countdown { player: 0, seconds: 0 }; COUNTDOWNS_SHOWN];
        let needed = usize::from(self.wonders_needed);
        if !self.conquest || needed == 0 {
            return (shown, 0);
        }
        let now = self.now_milliseconds().max(self.step_milliseconds().max(1));
        let mut found = 0usize;
        for team in self.teams.all() {
            let Some((player, since)) = self.wonder_leader(team.mask(), needed) else { continue };
            let elapsed = now.wrapping_sub(since) / 1000;
            #[allow(clippy::cast_possible_wrap, reason = "the original's int")]
            let left = (WONDER_SECONDS.wrapping_sub(elapsed) as i32).max(0);
            let made = Countdown { player, seconds: left.unsigned_abs() };
            // Into the sorted list: after every one with as few seconds or fewer.
            let at =
                shown[..found.min(COUNTDOWNS_SHOWN)].partition_point(|c| c.seconds <= made.seconds);
            if at < COUNTDOWNS_SHOWN {
                shown.copy_within(at..COUNTDOWNS_SHOWN - 1, at + 1);
                shown[at] = made;
            }
            found += 1;
        }
        let listed = found.min(COUNTDOWNS_SHOWN);
        assert!(shown[..listed].windows(2).all(|w| w[0].seconds <= w[1].seconds), "fewest first");
        assert!(
            shown[..listed].iter().all(|c| c.seconds <= WONDER_SECONDS),
            "within the half hour"
        );
        (shown, found)
    }

    /// The share of the wonder countdown `player`'s team has left, in percent, as the
    /// intelligence file keeps it (`+0x80`, the refresh `FUN_0047cbcc` disassembled at
    /// 0047ce33..0047cee1): 0, raised by each team holding the player whose
    /// `GetWonderVictoryLeader_0052c3f9` names a leader to `round(left / total × 100)`, with
    /// `left` that function's `dbworld` row 34 seconds less the seconds since (unclamped) and
    /// `total` the row's seconds (`+0x3c8`); the product rounds to nearest, ties to even
    /// (`FUN_0053ba92` on x87's default mode). The victory switch is not asked.
    pub(crate) fn wonder_share_left(&self, player: u8) -> i32 {
        let needed = usize::from(self.wonders_needed);
        let mut share = 0i32;
        if needed == 0 {
            return share;
        }
        let now = self.now_milliseconds().max(self.step_milliseconds().max(1));
        for team in self.teams.all() {
            let mask = team.mask();
            if mask >> player & 1 == 0 {
                continue;
            }
            let Some((_, since)) = self.wonder_leader(mask, needed) else { continue };
            let elapsed = now.wrapping_sub(since) / 1000;
            #[allow(clippy::cast_possible_wrap, reason = "the original's int")]
            let left = WONDER_SECONDS.wrapping_sub(elapsed) as i32;
            let part = f64::from(left) / f64::from(WONDER_SECONDS) * 100.0;
            let rounded = crate::scalar::X87::load_double(part).round();
            share = share.max(rounded);
        }
        assert!(share >= 0, "raised from 0 only");
        assert!(share <= 100, "at most the whole countdown");
        share
    }

    /// `GetWonderVictoryLeader_0052c3f9` for the team `mask` and `needed` wonders: each
    /// member's first `needed` wonders as (time, player), sorted, and the `needed`-th: its
    /// player and time; `None` when the members hold fewer (`HasEnoughWonders` 0052c3a0).
    fn wonder_leader(&self, mask: u32, needed: usize) -> Option<(u8, u32)> {
        // The `needed`-th of the members' first wonders is the `needed`-th earliest of all the
        // wonders they hold, so only that many are kept, sorted by time and then player.
        let mut first = [(u32::MAX, 0u8); WONDERS_MAX as usize];
        let mut count = 0usize;
        assert!(needed <= usize::from(WONDERS_MAX), "within the game's limit");
        for (_, unit) in self.kept_units().filter(|(_, u)| u.alive && u.wonder_listed) {
            if mask >> unit.owner & 1 == 0 {
                continue;
            }
            let entry = (unit.wonder_since, unit.owner);
            let at = first[..count].partition_point(|kept| *kept <= entry);
            if at < needed {
                let end = (count + 1).min(needed);
                first.copy_within(at..end - 1, at + 1);
                first[at] = entry;
                count = end;
            }
        }
        if needed == 0 || count < needed {
            return None;
        }
        let (since, player) = first[needed - 1];
        assert!(mask & (1 << player) != 0, "a member leads");
        Some((player, since))
    }

    /// Moves every standing wonder's stamp later by `milliseconds`, as the end of a cinematic
    /// does (`EEPlayer::ShiftUnitTimestamps_00554932` over each player's wonder list `+0x900`,
    /// from `EEScenarioManager::EndCinematic` 005a18d0), so the time a cinematic ran does not
    /// count toward holding them. The stamps are game milliseconds, so the length is added as
    /// it is.
    pub(crate) fn shift_wonders(&mut self, milliseconds: u32) {
        for unit in &mut self.units[..crate::map::index(self.unit_count)] {
            if unit.wonder_listed {
                unit.wonder_since = unit.wonder_since.saturating_add(milliseconds);
            }
        }
        let units = &self.units[..crate::map::index(self.unit_count)];
        assert!(units.iter().all(|u| !u.wonder_listed || u.wonder_since >= milliseconds));
        assert!(self.unit_count <= crate::units::UNIT_COUNT_MAX);
    }

    /// Every player but the world (slot 0) unselects all its units, as a cinematic starts
    /// (`EEScenarioManager::StartCinematic` 005a1cda calls `EEPlayer::UnselectAll` for players
    /// 1 on and copies the empty selection to the group at `+0x9bc`).
    pub(crate) fn unselect_all(&mut self) {
        for player in 1..u8::try_from(PLAYER_COUNT_MAX).expect("a slot") {
            self.clear_selection(player);
            self.view_nothing(player);
        }
        let units = &self.units[..crate::map::index(self.unit_count)];
        assert!(units.iter().all(|u| u.selected <= 1), "only the world's bit may stay");
        assert!(self.unit_count <= crate::units::UNIT_COUNT_MAX);
    }

    /// When `team` came to hold `needed` wonders: the N-th earliest of its members' wonders'
    /// times; `None` when it holds fewer.
    fn wonders_held(&self, team: u32, needed: usize) -> Option<u32> {
        let mut times: [u32; 1024] = [u32::MAX; 1024];
        let mut held = 0usize;
        let members =
            |u: &&crate::units::Unit| u.alive && u.wonder_listed && team & (1 << u.owner) != 0;
        for unit in self.kept_units().map(|(_, unit)| unit).filter(members) {
            crate::room::push("wonders of a team", &mut times, &mut held, unit.wonder_since);
        }
        assert!(needed > 0, "a number of wonders to hold");
        assert!(held <= times.len(), "a bounded count");
        if held < needed {
            return None;
        }
        times[..held].sort_unstable();
        assert!(times[..held].windows(2).all(|w| w[0] <= w[1]), "earliest first");
        Some(times[needed - 1])
    }
}

#[cfg(test)]
mod tests {
    use crate::world::tests::Fixture;

    /// After the end a tick moves the clock and makes its one draw and nothing else: a walking
    /// unit stays where the end found it, and two ended worlds with different units draw alike.
    /// A player who resigned before a cheat's end needs no result. A file's stop byte ends a
    /// world only when everyone in it is out.
    #[test]
    fn an_end_leaves_the_slots_past_the_players_in_use() {
        // `EndGame_00545d2a` walks the players from 1 below `DAT_009183cc`: with four slots and
        // three in use, the fourth (slot 3) keeps no result and stays in.
        let mut fixture = Fixture::new();
        fixture.players = 4;
        let mut world = fixture.world(4);
        world.set_players_in_use(3);
        assert_eq!(world.players_in_use(), 3, "three in use of four");
        world.end_game(true);
        assert!(world.over(), "ended");
        assert!(world.out(1) && world.out(2), "the players in use are out");
        assert!(!world.out(3), "the slot past them is left");
        assert_eq!(world.result_of(3), 0, "and has no result");
    }

    #[test]
    fn an_ended_game_only_keeps_time() {
        let mut fixture = Fixture::new();
        fixture.players = 4;
        let mut world = fixture.world(4);
        let walker = world.spawn(1, 1, 4.5, 6.5, None).unwrap();
        world.order_move(1, walker, (9, 6));
        world.step();
        world.step();
        world.resume_end(true);
        assert!(!world.over(), "players are still in");
        world.resign(3);
        world.end_game(true);
        assert!(world.over(), "ended, the third player resigned without a result");
        assert_eq!((world.result_of(1), world.result_of(3)), (1, 0));
        let before = *world.unit(walker).unwrap();
        let (tick, now) = (world.tick(), world.now_milliseconds());
        let mut expected = world.random;
        for _ in 0..5 {
            expected.generate();
            world.step();
        }
        assert_eq!(world.random_state(), expected.state(), "one draw a tick");
        assert_eq!((world.tick(), world.now_milliseconds()), (tick + 5, now + 250));
        let after = *world.unit(walker).unwrap();
        assert_eq!((after.x, after.y), (before.x, before.y), "nobody moves");
        world.resume_end(false);
        assert!(!world.over(), "a file that goes on");
        world.resume_end(true);
        assert!(world.over(), "a file that ended");
    }

    /// Two enemies each with one fighter, conquest on: when player 1's fighter dies, player 1
    /// is defeated, player 2 wins, and the game is over. Without conquest, nothing ends.
    #[test]
    fn the_last_side_standing_wins() {
        for conquest in [false, true] {
            let mut fixture = Fixture::new();
            fixture.players = 3;
            fixture.classes[1].keeps_player_alive = true;
            let mut world = fixture.world(3);
            world.set_conquest(conquest);
            let first = world.spawn(1, 1, 4.5, 6.5, None).unwrap();
            let second = world.spawn(2, 1, 8.5, 6.5, None).unwrap();
            world.set_war(1, 2, true);
            world.step();
            assert!(!world.over(), "both sides stand");
            let index = world.index_of(first).unwrap();
            world.units[crate::map::index(index)].hit_points = 0;
            world.kill(index);
            world.cinematic = true;
            world.step();
            assert!(!world.over(), "nothing is decided in a cinematic");
            world.cinematic = false;
            world.step();
            assert_eq!(world.over(), conquest);
            assert_eq!(world.player(1).unwrap().defeated, conquest);
            assert_eq!(world.player(2).unwrap().won, conquest);
            assert!(world.unit(second).unwrap().alive);
        }
    }

    /// Computer players go only to players in use that the file made computers: a new world's
    /// every slot past the world's; a file with four slots, three in use and its player 1 human
    /// leaves slot 2 alone; never slot 0.
    #[test]
    fn computer_slots_are_the_files_players_in_use() {
        let mut fixture = Fixture::new();
        fixture.players = 4;
        let mut world = fixture.world(4);
        assert_eq!(world.computer_slots(), 0b1110, "every player of a new world");
        world.set_players_in_use(3);
        assert_eq!(world.computer_slots(), 0b0110, "the players in use");
        world.set_computer_kinds(0b1101);
        assert_eq!(world.computer_slots(), 0b0100, "the file's computers among them");
    }

    /// The judgement walks only the players in use (`FUN_00531913` to `DAT_009183cc`): a world
    /// of four slots with three in use, players 1 and 2 each with a fighter, leaves the empty
    /// slot 3 without a result; with every slot in use, slot 3 is conquered at the first tick.
    #[test]
    fn only_the_players_in_use_are_judged() {
        for in_use in [3u32, 4] {
            let mut fixture = Fixture::new();
            fixture.players = 4;
            fixture.classes[1].keeps_player_alive = true;
            let mut world = fixture.world(4);
            world.set_conquest(true);
            world.set_players_in_use(in_use);
            world.spawn(1, 1, 4.5, 6.5, None).unwrap();
            world.spawn(2, 1, 8.5, 6.5, None).unwrap();
            world.step();
            assert!(!world.over(), "two players stand");
            assert_eq!(world.result_of(3), if in_use == 3 { 0 } else { 2 }, "slot 3");
            assert_eq!((world.result_of(1), world.result_of(2)), (0, 0), "the game goes on");
        }
    }

    /// The chat line of a new result (`SetGameResult_0055bcea`): player 1 conquered shows
    /// defeat on player 2's screen and nothing on its own; player 2's victory shows on player
    /// 1's; an unchanged result shows nothing.
    #[test]
    fn a_new_result_shows_a_chat_line() {
        let mut fixture = Fixture::new();
        fixture.players = 3;
        fixture.classes[1].keeps_player_alive = true;
        let mut world = fixture.world(3);
        world.set_conquest(true);
        let first = world.spawn(1, 1, 4.5, 6.5, None).unwrap();
        world.spawn(2, 1, 8.5, 6.5, None).unwrap();
        world.step();
        assert_eq!(world.result_line(1, 0, 2), None, "no result yet");
        let index = world.index_of(first).unwrap();
        world.units[crate::map::index(index)].hit_points = 0;
        world.kill(index);
        world.step();
        let line = world.result_line(1, 0, 2).expect("defeat shows");
        assert_eq!((line.title, line.text, line.qualified), (super::RESULT_TITLE, 0x7c46, false));
        assert_eq!(world.result_line(1, 0, 1), None, "not on the player's own screen");
        let (lines, _) = world.alerts().diplomacy_lines_since(0);
        let told = lines.filter(|l| l.kind == crate::alerts::DiplomacyKind::Result);
        assert!(told.map(|l| (l.from, l.amount)).eq([(1, 2), (2, 1)]), "each result once");
        assert_eq!(world.result_line(2, 0, 1).map(|l| l.text), Some(super::VICTORY_TEXT));
        assert_eq!(world.result_line(2, 1, 1), None, "an unchanged result");
    }

    /// A keeper made in the tick that kills the last one comes too late: its owner adds it after
    /// the judgement (005549d1 from 00545c8f, after 00531913), so player 1 is conquered, while
    /// player 2, who still has another, stands with both.
    #[test]
    fn a_unit_made_in_the_tick_does_not_keep_its_player() {
        let mut fixture = Fixture::new();
        fixture.players = 4;
        fixture.classes[1].keeps_player_alive = true;
        let mut world = fixture.world(4);
        world.set_conquest(true);
        let last = world.spawn(1, 1, 4.5, 6.5, None).unwrap();
        world.spawn(2, 1, 8.5, 6.5, None).unwrap();
        world.spawn(3, 1, 8.5, 9.5, None).unwrap();
        world.step();
        assert_eq!((1..4).map(|p| world.result_of(p)).max(), Some(0), "all stand");
        let mut made = false;
        world.step_with(&mut |world| {
            if made {
                return;
            }
            made = true;
            let index = world.index_of(last).unwrap();
            world.units[crate::map::index(index)].hit_points = 0;
            world.kill(index);
            world.spawn(1, 1, 5.5, 9.5, None).unwrap();
            world.spawn(2, 1, 8.5, 4.5, None).unwrap();
            assert_eq!(world.waiting_units().count(), 2, "both wait for the tick's end");
        });
        assert!(made, "the players thought");
        assert_eq!((world.result_of(1), world.result_of(2)), (2, 0), "too late for player 1");
        world.step();
        assert_eq!((world.result_of(2), world.result_of(3)), (0, 0), "the others go on");
    }

    /// An airplane finished by its airport (`UpdateProduction_00624df8`) in the tick that kills
    /// the last keeper is as late as any unit, and once its tick has ended it is a keeper.
    #[test]
    fn an_airplane_trained_in_the_tick_does_not_keep_its_player() {
        for kills in [true, false] {
            let mut fixture = Fixture::new();
            fixture.players = 4;
            fixture.classes[1].keeps_player_alive = true;
            let airplane = crate::classes::Class { unit_class: 3, ..fixture.classes[1] };
            fixture.classes.push(airplane);
            let class = u16::try_from(fixture.classes.len() - 1).unwrap();
            let mut world = fixture.world(4);
            world.set_conquest(true);
            let last = world.spawn(1, 1, 8.5, 9.5, None).unwrap();
            let airport = world.spawn(1, 4, 5.5, 5.5, None).unwrap();
            world.spawn(2, 1, 8.5, 6.5, None).unwrap();
            world.spawn(3, 1, 8.5, 4.5, None).unwrap();
            world.step();
            let at = world.index_of(airport).unwrap();
            world.queue_insert(at, 0, crate::units::Item::Unit(class));
            world.unit_mut(at).production_milliseconds = 1;
            if kills {
                let index = world.index_of(last).unwrap();
                world.unit_mut(index).hit_points = 0;
                world.kill(index);
            }
            let units = world.units().len();
            world.step();
            assert_eq!(world.unit(airport).unwrap().queue_length, 0, "finished");
            assert!(world.units().len() > units, "the airplane is out");
            assert_eq!(world.result_of(1), if kills { 2 } else { 0 }, "killed: {kills}");
            if !kills {
                assert_eq!(world.keepers()[1], 2, "both count between ticks");
            }
        }
    }

    /// A keeper made off the map in the tick that kills the last one (a trigger's with no point,
    /// `World::spawn_made_off_map`) comes as late as one on it: its `AddUnit` too waits for the
    /// tick's end. From the next tick on it keeps its player.
    #[test]
    fn a_unit_made_off_the_map_waits_for_the_tick_s_end_too() {
        for kills in [true, false] {
            let mut fixture = Fixture::new();
            fixture.players = 4;
            fixture.classes[1].keeps_player_alive = true;
            let mut world = fixture.world(4);
            world.set_conquest(true);
            let last = world.spawn(1, 1, 4.5, 6.5, None).unwrap();
            world.spawn(2, 1, 8.5, 6.5, None).unwrap();
            world.spawn(3, 1, 8.5, 9.5, None).unwrap();
            world.step();
            let kill = |world: &mut crate::world::World<'_>| {
                let index = world.index_of(last).unwrap();
                world.units[crate::map::index(index)].hit_points = 0;
                world.kill(index);
            };
            let mut made = false;
            world.step_with(&mut |world| {
                if made {
                    return;
                }
                made = true;
                if kills {
                    kill(world);
                }
                world.spawn_made_off_map(1, 1).unwrap();
                assert_eq!(world.waiting_units().count(), 1, "it waits for the tick's end");
            });
            assert!(made, "the players thought");
            assert_eq!(world.result_of(1), if kills { 2 } else { 0 }, "killed: {kills}");
            if !kills {
                kill(&mut world);
                world.step();
                assert_eq!(world.result_of(1), 0, "the one off the map keeps its player");
            }
        }
    }

    /// What keeps a player in (`FUN_005554fb`): a held unit (carried, `+0x1d8` set) does, an
    /// unfinished building does not. Player 1 holds only a held fighter and stands; player 2
    /// holds only a foundation and is defeated at the first tick. Two worlds agree.
    #[test]
    fn held_units_keep_and_foundations_do_not() {
        let mut sums = [0u64; 2];
        for sum in &mut sums {
            let mut fixture = Fixture::new();
            fixture.players = 3;
            fixture.classes[1].keeps_player_alive = true;
            fixture.classes[4].keeps_player_alive = true;
            let mut world = fixture.world(3);
            world.set_conquest(true);
            world.spawn_held(1, 1, None, 1 << 24 | 1).unwrap();
            let site = world.spawn(2, 4, 6.5, 6.5, Some(1)).unwrap();
            let index = world.index_of(site).unwrap();
            world.units[crate::map::index(index)].foundation = true;
            world.set_war(1, 2, true);
            world.step();
            assert!(!world.player(1).unwrap().defeated, "a held unit keeps its player");
            assert!(world.player(2).unwrap().defeated, "a foundation keeps nobody");
            *sum = world.checksum();
        }
        assert_eq!(sums[0], sums[1], "deterministic");
    }
}

#[cfg(test)]
pub(crate) mod wonder_tests {
    extern crate std;
    use crate::world::tests::Fixture;

    /// Makes class `class` a wonder as the original tells one: its tech of kind 4.
    pub(crate) fn make_wonder(fixture: &mut Fixture, class: usize) {
        let tech = crate::techs::Tech {
            id: 9990,
            kind: crate::epochs::WONDER_KIND,
            ..crate::techs::Tech::default()
        };
        let at = fixture.techs.partition_point(|t| t.id < tech.id);
        fixture.techs.insert(at, tech);
        fixture.classes[class].tech_id = 9990;
    }

    /// Holding the one wonder needed (the town center class, its tech made a wonder's) for
    /// half an hour wins: not a tick before, and the other player loses.
    #[test]
    fn a_wonder_held_half_an_hour_wins() {
        let mut fixture = Fixture::new();
        fixture.players = 3;
        make_wonder(&mut fixture, 4);
        fixture.classes[1].keeps_player_alive = true;
        let mut world = fixture.world(6);
        world.set_war(1, 2, true);
        world.set_war(2, 1, true);
        world.set_conquest(true);
        world.set_wonders_needed(1);
        world.spawn(1, 1, 3.5, 3.5, None).unwrap();
        world.spawn(2, 1, 8.5, 6.5, None).unwrap();
        world.spawn(1, 4, 6.5, 6.5, None).unwrap();
        let mut ended = None;
        let half_hour = super::WONDER_SECONDS * 1000 / 50;
        for _ in 0..half_hour + 5 {
            world.step();
            if world.over() {
                ended = Some(world.tick());
                break;
            }
        }
        let ended = ended.expect("the wonder wins");
        assert!(ended >= half_hour, "not before half an hour: {ended}");
        assert!(world.player(1).unwrap().won && world.player(2).unwrap().defeated);
    }

    /// A file's finished wonder (`ResolveReferences` 005e6024 calling `RegisterGainedUnit` with
    /// its second argument set) is listed with the file's stamp 0 and no statistic; the ticks
    /// never register it again, so it wins at half an hour of game time counted from 0, the
    /// tick before a wonder stamped by the first tick would.
    #[test]
    fn a_files_wonder_counts_from_zero() {
        let mut fixture = Fixture::new();
        fixture.players = 3;
        make_wonder(&mut fixture, 4);
        fixture.classes[1].keeps_player_alive = true;
        let mut world = fixture.world(6);
        world.set_war(1, 2, true);
        world.set_war(2, 1, true);
        world.set_conquest(true);
        world.set_wonders_needed(1);
        world.spawn(1, 1, 3.5, 3.5, None).unwrap();
        world.spawn(2, 1, 8.5, 6.5, None).unwrap();
        let wonder = world.spawn(1, 4, 6.5, 6.5, None).unwrap();
        world.set_loading(true);
        world.register_loaded_wonders();
        world.set_loading(false);
        let listed = world.unit(wonder).unwrap();
        assert!(listed.wonder_listed && listed.wonder_since == 0, "listed with the file's 0");
        let wonders = |world: &crate::world::World<'_>| {
            world.player(1).unwrap().statistics.last(crate::statistics::WONDERS)
        };
        assert_eq!(wonders(&world), 0, "the file's statistics stand");
        let half_hour = super::WONDER_SECONDS * 1000 / 50;
        let mut ended = None;
        for _ in 0..half_hour + 5 {
            world.step();
            assert_eq!(world.unit(wonder).unwrap().wonder_since, 0, "never stamped again");
            if world.tick() == 1 {
                // The teams are made by the first tick.
                let (shown, count) = world.wonder_countdowns();
                assert_eq!((count, shown[0].player), (1, 1), "counted down for its player");
            }
            if world.over() {
                ended = Some(world.tick());
                break;
            }
        }
        assert_eq!(wonders(&world), 0, "nor counted again");
        assert_eq!(ended, Some(half_hour), "half an hour from 0");
        assert!(world.player(1).unwrap().won && world.player(2).unwrap().defeated);
    }

    /// Two players at peace hold one wonder each: as one team (`crate::teams`) they hold the
    /// two needed (their second-earliest wonder's time), while either alone holds too few.
    #[test]
    fn allies_pool_their_wonders() {
        let mut fixture = Fixture::new();
        fixture.players = 3;
        make_wonder(&mut fixture, 4);
        let mut world = fixture.world(6);
        world.set_war(1, 2, false);
        world.set_war(2, 1, false);
        world.set_wonders_needed(2);
        world.spawn(1, 4, 6.5, 6.5, None).unwrap();
        world.spawn(2, 4, 4.5, 8.5, None).unwrap();
        world.step();
        let team = world.teams().all()[0].mask();
        assert_eq!(world.teams().len(), 1, "players 1 and 2 are one team");
        assert_eq!(team, 0b110);
        assert_eq!(world.wonders_held(team, 2), Some(50), "two wonders between them");
        assert_eq!(world.wonders_held(0b010, 2), None, "one alone is too few");
        assert_eq!(world.wonders_held(0b100, 2), None, "and so is the other");
    }

    /// The in-game form's wonder countdowns (`FUN_0064fd4e` over `GetWonderVictoryLeader_
    /// 0052c3f9`): two allies stamped on the same tick each hold one of the two wonders needed;
    /// sorted by time then player, the second entry is player 2's, so player 2 leads the team's
    /// countdown with the whole half hour left. Without victory allowed, or with more wonders
    /// needed than the team holds, none is listed.
    #[test]
    fn the_countdown_names_the_team_leader() {
        let mut fixture = Fixture::new();
        fixture.players = 3;
        make_wonder(&mut fixture, 4);
        let mut world = fixture.world(6);
        world.set_war(1, 2, false);
        world.set_war(2, 1, false);
        world.set_wonders_needed(2);
        world.spawn(1, 4, 6.5, 6.5, None).unwrap();
        world.spawn(2, 4, 4.5, 8.5, None).unwrap();
        world.step();
        assert_eq!(world.wonder_countdowns().1, 0, "victory not allowed yet");
        // Allowed after the step: the two allies are the last team, which would end the game.
        world.set_conquest(true);
        let (shown, count) = world.wonder_countdowns();
        assert_eq!(count, 1, "one team holds its wonders");
        assert_eq!(shown[0], super::Countdown { player: 2, seconds: super::WONDER_SECONDS });
        world.set_wonders_needed(3);
        assert_eq!(world.wonder_countdowns().1, 0, "too few wonders");
        // A NeoEE room may ask for more than the base game's six.
        world.set_conquest(false);
        for at in 0..6u8 {
            let (x, y) = (4.5 + f32::from(at % 3), 5.5 + f32::from(at / 3));
            world.spawn(1 + at % 2, 4, x, y, None).unwrap();
        }
        world.step();
        world.set_conquest(true);
        world.set_wonders_needed(8);
        assert_eq!(world.wonders_needed(), 8, "kept whole");
        assert_eq!(world.wonder_countdowns().1, 1, "eight held between the allies");
        world.set_wonders_needed(30);
        assert_eq!(world.wonder_countdowns().1, 0, "far too few");
    }

    /// The intelligence file's wonder share (`+0x80`, `FUN_0047cbcc`): two allies holding the
    /// two wonders needed share their team's whole countdown, 100, even with victory not
    /// allowed (the refresh does not ask); a player outside the team has 0; after 900 s it
    /// is 50, after 909 s (891 left, 49.5) it rounds to the even 50 with ties to even, and
    /// after 927 s (873 left, 48.5) to 48; with a third wonder needed it is 0 again.
    #[test]
    fn the_wonder_share_is_the_countdown_left_in_percent() {
        let mut fixture = Fixture::new();
        fixture.players = 4;
        make_wonder(&mut fixture, 4);
        let mut world = fixture.world(6);
        world.set_war(1, 2, false);
        world.set_war(2, 1, false);
        world.set_wonders_needed(2);
        world.spawn(1, 4, 6.5, 6.5, None).unwrap();
        world.spawn(2, 4, 4.5, 8.5, None).unwrap();
        world.step();
        assert_eq!(world.wonder_share_left(1), 100, "the whole countdown");
        assert_eq!(world.wonder_share_left(2), 100, "the ally's team too");
        assert_eq!(world.wonder_share_left(3), 0, "no countdown");
        let now = world.now_milliseconds();
        for (elapsed, share) in [(900u32, 50), (909, 50), (927, 48)] {
            // Both wonders stamped `elapsed` seconds ago (the difference is unsigned).
            for unit in world.units.iter_mut().filter(|u| u.alive && u.wonder_since > 0) {
                unit.wonder_since = now.wrapping_sub(elapsed * 1000);
            }
            assert_eq!(world.wonder_share_left(1), share, "{elapsed} s on");
        }
        world.set_wonders_needed(3);
        assert_eq!(world.wonder_share_left(1), 0, "too few wonders");
    }

    /// The last team (`FUN_00531913`): three players at war, conquest on. When player 1 is
    /// conquered its empty remainder takes in player 2's team only (`crate::teams`), so two
    /// teams stay and the game goes on; when player 2 falls too, player 3's is the last.
    #[test]
    fn the_last_of_three_teams_wins() {
        let mut fixture = Fixture::new();
        fixture.players = 4;
        fixture.classes[1].keeps_player_alive = true;
        let mut world = fixture.world(3);
        world.set_conquest(true);
        let first = world.spawn(1, 1, 3.5, 3.5, None).unwrap();
        let second = world.spawn(2, 1, 8.5, 6.5, None).unwrap();
        world.spawn(3, 1, 8.5, 9.5, None).unwrap();
        world.step();
        assert_eq!(world.teams().len(), 3, "a team each");
        for (unit, over) in [(first, false), (second, true)] {
            let index = world.index_of(unit).unwrap();
            world.units[crate::map::index(index)].hit_points = 0;
            world.kill(index);
            world.step();
            assert_eq!(world.over(), over);
        }
        assert!(world.player(1).unwrap().lost && world.player(2).unwrap().lost);
        assert!(world.player(3).unwrap().won);
    }

    /// Resigning (`FUN_00530bf8`) takes a player out without a result and out of its team, so
    /// with victory allowed the one left is the last team and wins; the end gives the one who
    /// left its result, defeat. Without victory allowed the game goes on.
    #[test]
    fn a_resignation_leaves_the_last_team() {
        for allowed in [false, true] {
            let mut fixture = Fixture::new();
            fixture.players = 3;
            fixture.classes[1].keeps_player_alive = true;
            let mut world = fixture.world(3);
            world.set_conquest(allowed);
            world.spawn(1, 1, 3.5, 3.5, None).unwrap();
            world.spawn(2, 1, 8.5, 6.5, None).unwrap();
            world.step();
            let action = crate::command::Action::Resign;
            let tick = world.tick();
            world.submit(crate::command::Command { tick, player: 1, sequence: 0, action }).unwrap();
            world.step();
            assert_eq!(world.over(), allowed);
            assert_eq!(world.player(2).unwrap().won, allowed);
            assert_eq!(world.player(1).unwrap().lost, allowed, "the end's result");
        }
    }

    /// A migration slot info naming a player with no slot (004b9a20) marks it out and lost at
    /// once, out of its team: player 2 is lost and the game, with player 1 the last team, is
    /// decided at the next tick; a second mark, or nature, changes nothing.
    #[test]
    fn a_player_who_did_not_come_back_is_marked_out_and_lost() {
        let mut fixture = Fixture::new();
        fixture.players = 3;
        fixture.classes[1].keeps_player_alive = true;
        let mut world = fixture.world(3);
        world.set_conquest(true);
        world.spawn(1, 1, 3.5, 3.5, None).unwrap();
        world.spawn(2, 1, 8.5, 6.5, None).unwrap();
        world.step();
        assert!(world.mark_out_lost(2), "marked");
        let marked = world.player(2).unwrap();
        assert!(marked.lost && marked.defeated && !marked.resigned, "out with defeat");
        assert!(!world.mark_out_lost(2), "once");
        assert!(!world.mark_out_lost(0), "nature never");
        world.step();
        assert!(world.over() && world.player(1).unwrap().won, "the last team wins");
    }

    /// Going out by `MarkPlayerOut` (0052e2b7) and leaving by `PlayerLeft` (00530bf8) differ:
    /// player 2, marked out and lost, has its out time stamped and the whole map in sight
    /// (`+0x465`); player 3, who leaves, is out and resigned (`+0xb44`) with no result, no
    /// stamp and no sight. Player 2 leaving after its defeat is not marked resigned. Without
    /// victory allowed the game goes on.
    #[test]
    fn going_out_and_leaving_differ() {
        let mut fixture = Fixture::new();
        fixture.players = 4;
        let mut world = fixture.world(4);
        world.set_conquest(false);
        for _ in 0..3 {
            world.step();
        }
        assert!(world.mark_out_lost(2), "marked");
        let marked = *world.player(2).unwrap();
        assert!(marked.defeated && marked.lost && !marked.resigned, "out with defeat");
        assert!(marked.out_milliseconds > 0 && world.sees_all(2), "stamped, sees all");
        let tick = world.tick();
        for (player, sequence) in [(3, 0), (2, 1)] {
            let action = crate::command::Action::Resign;
            world.submit(crate::command::Command { tick, player, sequence, action }).unwrap();
        }
        world.step();
        let left = *world.player(3).unwrap();
        assert!(left.resigned && left.defeated && !left.lost, "left before it was beaten");
        assert!(left.out_milliseconds == 0 && !world.sees_all(3), "no stamp, no sight");
        assert!(!world.player(2).unwrap().resigned, "beaten before it left");
        assert!(!world.over(), "the game goes on");
    }

    /// The options form's Resign (`EEMResign::Execute` 004bb906, `Action::Concede`) is a
    /// defeat: out with result 2, the time stamped and the map in sight; with victory allowed
    /// the one left wins at the next judgement. A second resignation changes nothing.
    #[test]
    fn conceding_is_a_defeat() {
        let mut fixture = Fixture::new();
        fixture.players = 3;
        fixture.classes[1].keeps_player_alive = true;
        let mut world = fixture.world(3);
        world.set_conquest(true);
        world.spawn(1, 1, 3.5, 3.5, None).unwrap();
        world.spawn(2, 1, 8.5, 6.5, None).unwrap();
        world.step();
        let tick = world.tick();
        let action = crate::command::Action::Concede;
        world.submit(crate::command::Command { tick, player: 2, sequence: 0, action }).unwrap();
        world.step();
        let conceded = *world.player(2).unwrap();
        assert!(conceded.lost && conceded.defeated && !conceded.resigned, "a defeat");
        assert!(conceded.out_milliseconds > 0 && world.sees_all(2), "marked out");
        assert!(world.over() && world.player(1).unwrap().won, "the last team wins");
        assert!(!world.mark_out_lost(2), "once");
    }
}
