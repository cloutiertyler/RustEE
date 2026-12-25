//! The way between the menus and a game, as the original's forms lead
//! (`notes/private/campaigns.md` 6):
//! which menu screen a game goes back to when the person leaves it, and how the port gets there.
//!
//! The original keeps one process and a stack of forms. The campaign screen's Start Game
//! (`EEUIECSSEStartScenario::ProcessEvent` 005c1f05) swaps the briefing (form 19) in for the
//! campaign screen; the briefing's Start loads the game, the loading screen pushed over the
//! briefing (`ShowLoadingScreen_006601d9`); leaving the game swaps the post-game summary (form
//! 25) in for the main game form (`EEUserInterface::LeaveMap` 0065fa2f), and the summary's Exit
//! (`EEUIEPGSEExit::ProcessEvent` 005d3143) in a campaign game reopens the campaign's tags and
//! swaps the campaign screen back in with its opening event, which lists the scenarios from the
//! player's progress and selects the next to play; outside a campaign it pops (message 0x419).
//!
//! The port runs the menus and each game as separate runs of the program, so that every game
//! still builds its world from its file exactly as a fresh start does. A game that ends goes back
//! by starting the menus again on the screen the original would show ([`Menu`],
//! `--menus WHERE`), and the menus start a game as before (`--scenario` with `--briefing`).

/// A menu screen a game goes back to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Menu {
    /// The main menu.
    Main,
    /// The scenario screen (form 20), which the briefing's Back swaps in for a scenario the
    /// scenario screen loaded (`EEUIESIEBack::ProcessEvent` 005d6d55 with `+0xa3` clear: form
    /// 0x14).
    Scenarios,
    /// The saved game screen (form 13), from the single-player menu.
    SavedGames,
    /// The random map setup screen.
    Setup,
    /// The play campaign form (form 8): where the campaign screen was pushed from, which the
    /// briefing's Back pops back to in a campaign (`+0xa3` set: message 0x419).
    PlayCampaign,
    /// The campaign screen (form 33) on this campaign, as the summary's Exit opens it.
    Campaign(String),
    /// The lobby's LAN screen, where the main menu's Multiplayer leads.
    Lan,
}

/// The two campaigns whose screen lists every scenario: the summary's Exit sets the campaign
/// manager's `+0x10c` when the campaign's name is one of the two static names it compares
/// (`_mbsicmp` against `DAT_00913aec` and `DAT_00913ad4`, the demo and the learning campaign
/// as `FUN_00675bfd` pairs them with strings 0x37 and 0x36), and clears it otherwise.
pub const LISTING_ALL: [&str; 2] = ["EEDemo", "EELearningCampaign"];

/// Whether campaign `name`'s screen lists every scenario (`LISTING_ALL`, compared ignoring
/// case as `_mbsicmp` compares).
pub fn lists_all(name: &str) -> bool {
    let all = LISTING_ALL.iter().any(|n| n.eq_ignore_ascii_case(name));
    assert!(!name.is_empty() || !all, "an empty name is no campaign");
    assert!(LISTING_ALL.iter().all(|n| n.starts_with("EE")), "the static names");
    all
}

/// What a game was started from, for where it goes back to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// A campaign's scenario, written out by the campaign screen.
    Campaign,
    /// A scenario from the scenario screen.
    Scenario,
    /// A saved game from the saved game screen.
    SavedGame,
    /// A random map from the setup screen.
    RandomMap,
    /// A network game from the LAN screen's room.
    Lan,
}

/// Where the summary's Exit goes (005d3143): in a campaign game, the campaign screen on
/// `campaign` (the game's campaign flag `DAT_0091840f` set; the campaign archive reopened with
/// `OpenCampaignArchive_00672f9f`, which the menus do as they open it); otherwise back where the
/// game was started from (message 0x419 with 0: `UIManager::Pop`, [`popped`]).
pub fn after_summary(campaign: Option<&str>, source: Source) -> Menu {
    let menu = match campaign {
        Some(name) if !name.is_empty() => Menu::Campaign(name.to_string()),
        _ => popped(source),
    };
    assert!(campaign.is_none_or(str::is_empty) || matches!(menu, Menu::Campaign(_)));
    assert!(menu != Menu::Main, "a game goes back to the screen it came from");
    menu
}

/// The screen under a game that is left without the summary's campaign step: `LeaveMap` pops
/// back to the main game form and the summary replaces it (or with a single statistics record
/// it only pops), so the form under the game shows, the one the loading screen was pushed over
/// (`ShowLoadingScreen_006601d9`) **[likely: for a scenario that is the briefing, which the
/// port shows only inside a game, so the screen under the briefing is taken; for a random map
/// the setup screen; for a saved game the saved game screen]**. Under a network game that is
/// the lobby (`CancelGame` 0065fb7c leaves by `LeaveMap` like any other game), so its players
/// come back to the LAN screen and can host or join the next one.
pub fn popped(source: Source) -> Menu {
    let menu = match source {
        Source::Campaign => Menu::PlayCampaign,
        Source::Scenario => Menu::Scenarios,
        Source::SavedGame => Menu::SavedGames,
        Source::RandomMap => Menu::Setup,
        Source::Lan => Menu::Lan,
    };
    assert!(menu != Menu::Main, "a screen past the main menu");
    assert!(!matches!(menu, Menu::Campaign(_)), "only the summary's Exit reopens a campaign");
    menu
}

/// Where the briefing's Back goes before play (`EEUIESIEBack::ProcessEvent` 005d6d55, its
/// `+0xa1` and `+0xa2` clear): with `+0xa3` set, which the campaign screen's Start Game sets
/// (005c1f05), message 0x419 pops back under the campaign screen the briefing replaced, to the
/// play campaign form (`StartCampaign` 005d1aab pushed the campaign screen there, message 0x414);
/// with it clear, the scenario screen (form 0x14) is swapped in.
pub fn after_briefing_back(campaign: bool) -> Menu {
    let menu = if campaign { Menu::PlayCampaign } else { Menu::Scenarios };
    assert!(campaign == (menu == Menu::PlayCampaign), "the campaign's flag decides");
    assert!(!matches!(menu, Menu::Campaign(_)), "Back never reopens the campaign screen");
    menu
}

/// The word `--menus` takes for `menu`.
pub fn encode(menu: &Menu) -> String {
    let word = match menu {
        Menu::Main => "main".to_string(),
        Menu::Scenarios => "scenarios".to_string(),
        Menu::SavedGames => "saved-games".to_string(),
        Menu::Setup => "setup".to_string(),
        Menu::PlayCampaign => "play-campaign".to_string(),
        Menu::Campaign(name) => format!("campaign:{name}"),
        Menu::Lan => "lan".to_string(),
    };
    assert!(!word.is_empty(), "a word");
    assert!(!word.starts_with("--"), "not a flag");
    word
}

/// The screen `word` names (the inverse of [`encode`]); `None` for anything else. A campaign's
/// name is a file name in the campaigns folder: no separator, no leading dot.
pub fn decode(word: &str) -> Option<Menu> {
    let menu = match word {
        "main" => Menu::Main,
        "scenarios" => Menu::Scenarios,
        "saved-games" => Menu::SavedGames,
        "setup" => Menu::Setup,
        "play-campaign" => Menu::PlayCampaign,
        "lan" => Menu::Lan,
        _ => {
            let name = word.strip_prefix("campaign:")?;
            let bad = |c: char| matches!(c, '/' | '\\' | ':') || c.is_control();
            if name.is_empty() || name.starts_with('.') || name.contains(bad) || name.len() > 255 {
                return None;
            }
            Menu::Campaign(name.to_string())
        }
    };
    assert_eq!(encode(&menu), word, "a round trip");
    Some(menu)
}

/// The arguments of the run that shows the menus on `menu`: no intro, as the original goes back
/// to its forms without the logos (`PlayIntroMovies_00538867` runs once, at start-up).
pub fn menus_arguments(menu: &Menu) -> Vec<String> {
    let arguments = vec!["--menus".to_string(), encode(menu), "--no-intro".to_string()];
    assert_eq!(arguments.len(), 3, "the flag, its screen and no intro");
    assert!(decode(&arguments[1]).as_ref() == Some(menu), "read back as given");
    arguments
}

/// The arguments of the run that plays a scenario the menus start: `--scenario` and its path,
/// with its briefing first when `briefing` (`--briefing`: the campaign screen's and the scenario
/// screen's starts open the briefing, form 19, before the game loads), at the `difficulty` the
/// menus keep (`--difficulty`, `sim::Sim::set_difficulty`).
pub fn scenario_arguments(
    path: &std::ffi::OsStr,
    (briefing, difficulty): (bool, u8),
) -> Vec<std::ffi::OsString> {
    let mut arguments = vec![std::ffi::OsString::from("--scenario"), path.to_os_string()];
    if briefing {
        arguments.push(std::ffi::OsString::from("--briefing"));
    }
    arguments.push(std::ffi::OsString::from("--difficulty"));
    arguments.push(std::ffi::OsString::from(difficulty.to_string()));
    assert!(!path.is_empty(), "a scenario's path");
    assert_eq!(arguments.len(), 4 + usize::from(briefing), "the path, and the briefing asked");
    arguments
}

#[cfg(test)]
mod tests {
    use super::{Menu, Source};

    /// The summary's Exit reopens a campaign's screen in a campaign game and pops back
    /// otherwise; the briefing's Back follows the campaign flag `+0xa3` (005d6d55).
    #[test]
    fn the_original_forms_lead_back() {
        assert_eq!(
            super::after_summary(Some("EETheGreeks"), Source::Campaign),
            Menu::Campaign("EETheGreeks".into())
        );
        assert_eq!(super::after_summary(None, Source::Scenario), Menu::Scenarios);
        assert_eq!(super::after_summary(None, Source::RandomMap), Menu::Setup);
        assert_eq!(super::after_summary(None, Source::Lan), Menu::Lan, "to play another");
        assert_eq!(super::after_summary(None, Source::SavedGame), Menu::SavedGames);
        assert_eq!(super::after_summary(Some(""), Source::Campaign), Menu::PlayCampaign);
        assert_eq!(super::after_briefing_back(true), Menu::PlayCampaign);
        assert_eq!(super::after_briefing_back(false), Menu::Scenarios);
    }

    /// Only the demo and the learning campaign list every scenario, by name ignoring case.
    #[test]
    fn two_campaigns_list_every_scenario() {
        assert!(super::lists_all("EELearningCampaign"));
        assert!(super::lists_all("eelearningcampaign"));
        assert!(super::lists_all("EEDemo"));
        assert!(!super::lists_all("EETheGreeks"));
        assert!(!super::lists_all(""));
    }

    /// Every screen survives the command line, and a campaign name that could leave the
    /// campaigns folder does not.
    #[test]
    fn the_screens_round_trip_on_the_command_line() {
        let all = [
            Menu::Main,
            Menu::Scenarios,
            Menu::SavedGames,
            Menu::Setup,
            Menu::PlayCampaign,
            Menu::Campaign("EETheBritish".into()),
            Menu::Lan,
        ];
        for menu in all {
            let arguments = super::menus_arguments(&menu);
            assert_eq!(super::decode(&arguments[1]), Some(menu));
        }
        for bad in ["", "campaign:", "campaign:../x", "campaign:.x", "campaign:a\\b", "other"] {
            assert_eq!(super::decode(bad), None, "{bad}");
        }
        let path = std::ffi::OsStr::new("game/campaign/EETheGreeks/a.scn");
        assert_eq!(super::scenario_arguments(path, (true, 2)).len(), 5);
        assert_eq!(super::scenario_arguments(path, (false, 2))[0], "--scenario");
    }
}
