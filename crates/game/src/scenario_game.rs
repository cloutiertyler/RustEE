//! The options' flag `+0x409` (`DAT_00918819`): the game was set up from a scenario's file.
//!
//! **Where it comes from [sure, read in the machine code].** The options' constructor clears it
//! (00524fe9) and their copy carries it (00524ddd). `EEGameStateLoader::SetUpGame` (0052599b)
//! sets it itself, in the options it has just read into the game-state record (they start 8 bytes
//! in, so `+0x411` there: 00525f8d, 00525faa), for every game whose kind (`+0x3d8`) is neither
//! a random map (0), the editor's blank one (3) nor a saved game (2): that is, a scenario (1),
//! alone or over a network, and a campaign's (4), whatever the file's header holds. A saved game
//! keeps its header's. It is not the Record Game option, which is `+0x405`: the registry reader
//! `FUN_0052a19a` fills a record 4 bytes out of step with the options (its `+0x3ec` is the game
//! variant, the options' `+0x3e8`).
//!
//! **What reads it**, every instruction that names `0x918819`, or `+0x519` of the world or
//! `+0x409` of the options **[sure]**:
//!
//! | Where | With the flag set |
//! | --- | --- |
//! | `StartTrainingOrResearch` 005e896f, `CanBuildTech` 0055581f | no limit on the limited units (heroes) |
//! | `EEMResearchTechnology::Execute` 004bbf38, 004bbfa7 | a limited unit is started at every selected building, as any unit |
//! | `AddPriestsProphetsHeroes` 00494725 | a computer player's hero joins an attack past the limit |
//! | `MarkPlayerOut` 0052e2d4 | a player who loses does not see the whole map |
//! | `IsDeathmatchGame` 0043114e | never a deathmatch ([`crate::computer::is_deathmatch`]) |
//! | `CanBuyCivilization` 00524ecd | no civilization timer, and a purchase always allowed |
//! | `SendCivUpgradesPurchased` 006687d7 | no premade table check |
//! | 004727c3, 00472b83 | computer players say nothing of a wonder's attack or defence |
//! | the options form 005d1004 | Resign hidden |
//! | `FUN_0052f853` 0052f8f3 | the end's record floors the economy as an online game's |
//! | `EEPhysics::Update` 00546eba | the civilization builder's button, the interface's |

use crate::units::LIMITED_UNITS_MAX;
use crate::world::World;

impl World<'_> {
    /// Whether the game was set up from a scenario's file (`DAT_00918819`).
    pub fn scenario_game(&self) -> bool {
        self.scenario_game
    }

    /// Sets it, as the game's set-up does: true for a scenario's or a campaign's game, a saved
    /// game's from its header.
    pub fn set_scenario_game(&mut self, scenario_game: bool) {
        self.scenario_game = scenario_game;
        assert_eq!(self.scenario_game(), scenario_game, "as given");
    }

    /// Whether `player` has as many limited units as it may (`+0xae8`, 1), counting the living
    /// and those in production as asked; never in a scenario's game, which has no limit.
    pub(crate) fn limited_units_full(&self, player: u8, alive: bool, production: bool) -> bool {
        assert!(alive || production, "one count asked at least");
        let full = !self.scenario_game
            && self.limited_units(player, alive, production) >= LIMITED_UNITS_MAX;
        assert!(!full || !self.scenario_game, "a scenario's game has no limit");
        full
    }

    /// `EEGameOptions::CanBuyCivilization` (00524ebb): not in the scenario editor's test play
    /// (`EEUIManager+0x13c`), nor in a scenario's game.
    pub(crate) fn can_buy_civilization(&self) -> bool {
        let can = !self.recording.editor_test && !self.scenario_game;
        assert!(!can || !self.recording.editor_test, "never in the editor");
        assert!(!can || !self.scenario_game, "never in a scenario");
        can
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use crate::can_build::Limited;
    use crate::units::LIMITED_UNIT_KIND;
    use crate::world::tests::Fixture;

    /// `MarkPlayerOut_0052e2b7` (0052e2d4): a defeated player sees the whole map in a lobby's
    /// game and not in a scenario's; a winner, whose call is forced, sees it in both.
    #[test]
    fn a_scenario_s_loser_keeps_its_fog() {
        for (scenario, result, sees) in
            [(false, 2, true), (true, 2, false), (false, 1, true), (true, 1, true)]
        {
            let mut fixture = Fixture::new();
            let world = &mut fixture.world(5);
            world.set_scenario_game(scenario);
            assert!(!world.sees_all(2), "fogged while it plays");
            world.conclude(2, result);
            assert_eq!(world.sees_all(2), sees, "scenario {scenario}, result {result}");
        }
    }

    /// The limited units' limit (005e896f, 0055581f) holds outside a scenario's game alone.
    #[test]
    fn a_scenario_has_no_limit_on_heroes() {
        let mut fixture = Fixture::new();
        fixture.classes[2].unit_kind = LIMITED_UNIT_KIND;
        let world = &mut fixture.world(5);
        assert!(!world.limited_units_full(1, true, true), "none yet");
        world.spawn(1, 2, 4.5, 4.5, None).expect("a hero");
        assert!(world.limited_units_full(1, true, true), "one is the limit");
        assert!(!world.limited_units_full(1, false, true), "none in production");
        assert!(!world.limited_allows(1, 2, Limited::Both), "CanBuildTech refuses");
        world.set_scenario_game(true);
        assert!(!world.limited_units_full(1, true, true), "no limit");
        assert!(world.limited_allows(1, 2, Limited::Both), "CanBuildTech passes");
    }

    /// `CanBuyCivilization` (00524ebb) is false in a scenario's game, so a host's timer stops in
    /// its first tick there (`UpdateCivilizationTimer_0054778a`).
    #[test]
    fn a_scenario_s_host_keeps_no_civilization_timer() {
        for (scenario, flags) in [(false, 1), (true, 0)] {
            let mut fixture = Fixture::new();
            let world = &mut fixture.world(5);
            world.set_hosting(true);
            world.set_scenario_game(scenario);
            assert_eq!(world.can_buy_civilization(), !scenario);
            world.step();
            assert_eq!(world.civilization_timer().flags(), flags, "scenario {scenario}");
        }
    }
}
