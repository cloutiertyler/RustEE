//! The in-game form's update (`FUN_0064fd4e`, run from `EEUIFMainGame::CopyData` 0064e197
//! whenever its poll has ticked): what it shows and hides of the main game form ("Scott Main
//! Game Form", form 11) each time, and the population it writes. The other parts are drawn where
//! they live: the stockpiles and the wonder countdowns by `Hud::draw_labels` and
//! `Hud::draw_countdowns`, the clock by `crate::clock`, the paused notice by
//! `crate::network_pause`, the hover pointer by `crate::hover`.
//!
//! Every third poll the update marks the minimap to be drawn again (`+0x5d0`, `vtable+100`),
//! which the port does every frame. The player lag icons ("SRMPlayerLag Bitmap 01" to "08",
//! controls 331 to 338, `textures\Network`, hidden in the data) show for each bit set in the low
//! word of `DAT_00918e94` (bit 0 player 1 in Bitmap 08, up to bit 7 player 8 in Bitmap 01; the
//! controls at form `+0x3f0` down to `+0x3d4`), each tinted its player's `+0x438` colour
//! ([`lag_icons`], `Hud::draw_lag_icons`). `EEMLagStatus::Execute` (004b805e, not a function in
//! the export; read from the disassembly: `mov ax, [ecx+0x10]; mov [0x918e94], ax`, then
//! `FUN_00662019` on `DAT_0091977c` with that word and the byte `+0x12`) stores the
//! host's lagging mask there, which the port keeps as `Session::lag`, a LAN game's from
//! `won::peer::Note::Lag`.

/// The main game form's "Game Info (Briefing)" button (`dbuicontrols` 578, form index 109) and
/// "Large Scen Briefing Alert" (3067, form index 235).
pub const BRIEFING_BUTTON: u32 = 578;
pub const BRIEFING_ALERT: u32 = 3067;
/// The main game form's "Previous Messages" button (3270, form index 253).
pub const PREVIOUS_MESSAGES: u32 = 3270;

/// The main game form's controls the update hides now (0064fd4e near its end): the briefing
/// button and the large alert when the scenario has no briefing (the scenario manager's
/// `+0x1e4`, the length of its sixth text at `+0x1d8`, its briefing; `EESEInstructions::
/// UpdateControlsFromData` 005623ab lays its texts at `+0x174` in steps of 0x14), and the
/// Previous Messages button while the chat history is empty (`GetChatLogEntryCount_005c2c07`).
/// With a briefing the button shows, and the alert while it blinks (`crate::briefing::Briefing`).
pub fn hidden(briefing: &str, said: usize) -> Vec<u32> {
    let mut hidden = Vec::with_capacity(3);
    if briefing.is_empty() {
        hidden.extend([BRIEFING_BUTTON, BRIEFING_ALERT]);
    }
    if said == 0 {
        hidden.push(PREVIOUS_MESSAGES);
    }
    assert!(hidden.len() <= 3, "three controls at most");
    assert_eq!(hidden.contains(&PREVIOUS_MESSAGES), said == 0, "the history's button");
    hidden
}

/// The lag icons the update shows for the lagging mask `lagging` (the low word of
/// `DAT_00918e94`): for each of the low eight bits set, the player it names (bit `i` the
/// player in slot `i + 1`, `DAT_00918378[i]`, whose `+0x438` colour tints it) and the number of
/// its "SRMPlayerLag Bitmap" (bit 0 Bitmap 08, form `+0x3f0`, down to bit 7 Bitmap 01, `+0x3d4`).
/// The high byte is never read.
pub fn lag_icons(lagging: u16) -> Vec<(u8, u32)> {
    let shown: Vec<(u8, u32)> = (0..8u8)
        .filter(|bit| lagging >> bit & 1 == 1)
        .map(|bit| (bit + 1, 8 - u32::from(bit)))
        .collect();
    assert!(shown.len() <= 8, "eight icons at most");
    assert!(shown.iter().all(|(player, number)| u32::from(*player) + number == 9), "paired");
    shown
}

/// The population label's text for `player` (0064fd4e): `"%d/%d"` (008b706c) of the population
/// its added units take (`EEPlayer::CountPopulation_00556e11(0, 0)`, `+0xb10`) and its cap (the
/// player's `vtable+0x7c`, `GetPopulationCap` 00556ebc: the game's limit shared, plus its two
/// bonuses). Always both numbers: with no limit the cap is the bonuses alone, which the port
/// keeps for the simulation only, so it shows 0 there **[port: bonuses with no limit]**.
pub fn population(world: &game::world::World<'_>, player: u8) -> String {
    let count = world.count_population(player, false, false);
    let cap = world.population_cap(player).unwrap_or(0);
    let text = format!("{count}/{cap}");
    assert!(text.contains('/'), "a count over a cap");
    // The count may be below 0 (`World::population_used`), and `%d` shows it so.
    assert!(text.chars().all(|c| c.is_ascii_digit() || "/-".contains(c)), "two numbers");
    text
}

#[cfg(test)]
mod tests {
    use super::{BRIEFING_ALERT, BRIEFING_BUTTON, PREVIOUS_MESSAGES, hidden};

    /// The briefing button and its alert hide without a briefing, the Previous Messages button
    /// while nothing was said; with both, nothing hides.
    #[test]
    fn the_update_hides_what_has_nothing_to_show() {
        assert_eq!(hidden("", 0), vec![BRIEFING_BUTTON, BRIEFING_ALERT, PREVIOUS_MESSAGES]);
        assert_eq!(hidden("", 3), vec![BRIEFING_BUTTON, BRIEFING_ALERT]);
        assert_eq!(hidden("Defeat the French.", 0), vec![PREVIOUS_MESSAGES]);
        assert!(hidden("Defeat the French.", 1).is_empty());
    }

    /// The lag icons follow the low eight bits of the mask: bit 0 is player 1 in Bitmap 08, bit
    /// 7 player 8 in Bitmap 01, as the update walks the controls from `+0x3f0` down with a
    /// doubling bit; bits from 8 up show nothing.
    #[test]
    fn the_lag_icons_follow_the_mask() {
        assert!(super::lag_icons(0).is_empty(), "no one lags");
        assert_eq!(super::lag_icons(1), vec![(1, 8)]);
        assert_eq!(super::lag_icons(0x80), vec![(8, 1)]);
        assert_eq!(super::lag_icons(0b101), vec![(1, 8), (3, 6)]);
        assert!(super::lag_icons(0xff00).is_empty(), "only the low eight bits");
    }

    /// Over Waterloo's world the population label is the added units' population over the cap,
    /// as `CountPopulation(0, 0)` and `GetPopulationCap` give them, for every player.
    #[test]
    fn the_population_is_the_players_count_over_its_cap() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let scenario =
            root.join("game/campaigns/EETheBritish/scenarios/een1ve1s_the battle of waterloo.scn");
        if !scenario.exists() || !root.join("game/data/db").exists() {
            eprintln!("no game data; skipping");
            return;
        }
        let path = scenario.to_str().unwrap();
        let mut simulation = crate::sim::Sim::from_path(&root, path).unwrap();
        let world = simulation.world().unwrap();
        for player in 1..world.player_count() {
            if world.player(player).is_none() {
                continue;
            }
            let count = world.count_population(player, false, false);
            let cap = world.population_cap(player).unwrap_or(0);
            assert_eq!(super::population(&world, player), format!("{count}/{cap}"));
        }
        assert!(world.count_population(1, false, false) > 0, "Waterloo's armies take room");
    }
}
