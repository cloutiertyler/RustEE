//! A party of any table, for hunting: the room, the people, the happenings and the length come
//! from the environment, so a script can play many different long games and read their lines.
//!
//! `EE_LAN_PEOPLE` and `EE_LAN_COMPUTERS` (defaults 4 and 2), `EE_LAN_OPTIONS` the room's options
//! as `option:value` pairs joined by commas (the numbers of `lockstep::original_room`: 1 map
//! size, 2 map type, 3 resources, 4 starting epoch, 5 ending epoch, 7 difficulty, 9 unit limit),
//! `EE_LAN_HAPPENINGS` as `tick:kind:peer[:milliseconds]` joined by commas (kinds `pause`,
//! `leave`, `resign`, `train`, `cut`, `stall`, `save`, `autosave`, `presssave`, `quicksave`), and
//! `EE_LAN_TICKS` the length. `EE_LAN_SAVE` is a saved game (`.ees`) its own people meet over, for
//! `EE_LAN_TICKS` more ticks, and `EE_LAN_RECORD` a folder that keeps every peer's recording, for
//! `cargo oracle recording`. Without `EE_LAN_PEOPLE` the test does nothing.

use super::*;

/// The happenings the text names; an error names the piece that is not one.
fn happenings(text: &str) -> Result<Vec<(u32, Happening)>, String> {
    let mut found = Vec::new();
    for piece in text.split(',').filter(|p| !p.is_empty()) {
        let parts: Vec<&str> = piece.split(':').collect();
        let number = |at: usize| -> Result<u64, String> {
            parts.get(at).and_then(|p| p.parse().ok()).ok_or_else(|| format!("bad piece {piece}"))
        };
        let tick = u32::try_from(number(0)?).map_err(|_| format!("bad tick in {piece}"))?;
        let peer = |parts_at: usize| number(parts_at).map(|n| usize::try_from(n).unwrap_or(0));
        let happening = match parts.get(1).copied().unwrap_or("") {
            "pause" => Happening::Pause(peer(2)?),
            "leave" => Happening::Leave(peer(2)?),
            "resign" => Happening::Resign(peer(2)?),
            "train" => Happening::Train(peer(2)?),
            "cut" => Happening::Cut(peer(2)?),
            "stall" => Happening::Stall(peer(2)?, number(3)?),
            "save" => Happening::Save,
            "autosave" => Happening::AutoSave,
            "presssave" => Happening::PressSave(peer(2)?),
            "quicksave" => Happening::QuickSave(peer(2)?),
            _ => return Err(format!("bad kind in {piece}")),
        };
        found.push((tick, happening));
    }
    assert!(found.len() <= 64, "a bounded list");
    Ok(found)
}

/// The option pairs the text names.
fn options(text: &str) -> Result<Vec<(u8, i32)>, String> {
    let mut found = Vec::new();
    for piece in text.split(',').filter(|p| !p.is_empty()) {
        let (option, value) = piece.split_once(':').ok_or_else(|| format!("bad option {piece}"))?;
        let option: u8 = option.parse().map_err(|_| format!("bad option {piece}"))?;
        let value: i32 = value.parse().map_err(|_| format!("bad option {piece}"))?;
        if option >= room::OPTIONS {
            return Err(format!("no option {option}"));
        }
        found.push((option, value));
    }
    Ok(found)
}

/// Plays the party the environment describes; every world's checksum is compared at every tick
/// they share (`play`), and who is left, and what each peer was told, is printed.
#[test]
fn a_party_of_the_environments_table_plays_alike() {
    let Ok(people) = std::env::var("EE_LAN_PEOPLE") else { return };
    if !data() {
        return;
    }
    let text = |name: &str| std::env::var(name).unwrap_or_default();
    let people: usize = people.parse().unwrap();
    let computers: usize = text("EE_LAN_COMPUTERS").parse().unwrap_or(2);
    let save = std::env::var_os("EE_LAN_SAVE").map(std::path::PathBuf::from);
    let names = save.as_deref().map(resume::people_of).unwrap_or_default();
    let table = Table {
        people: if save.is_some() { names.len() } else { people },
        computers: if save.is_some() { 0 } else { computers },
        options: options(&text("EE_LAN_OPTIONS")).unwrap(),
        save,
        names,
        ..Table::default()
    };
    let ticks: u32 = text("EE_LAN_TICKS").parse().unwrap_or(3000);
    let happenings = happenings(&text("EE_LAN_HAPPENINGS")).unwrap();
    let Some(started) = meet(&table) else { return };
    let from = match started[0].build {
        Build::SavedGame(_) => Machine::of(&started[0]).sim.world().unwrap().tick(),
        _ => 0,
    };
    let recorded = std::env::var_os("EE_LAN_RECORD").is_some();
    let trouble = Trouble { recorded, ..Trouble::default() };
    let played = play(started, (people as u64, from + ticks), trouble, &happenings);
    eprintln!("LAN HUNT: playing {:?}, compared {} ticks", played.playing, played.compared);
    assert!(played.compared > 0, "worlds were compared");
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The environment's happening and option texts read as the tests write them.
    #[test]
    fn the_hunts_texts_are_read() {
        let found = happenings("200:leave:4,400:pause:1,900:stall:2:3000,1000:save").unwrap();
        assert_eq!(found[0], (200, Happening::Leave(4)));
        assert_eq!(found[2], (900, Happening::Stall(2, 3000)));
        assert_eq!(found[3], (1000, Happening::Save));
        assert!(happenings("200:dance:1").is_err(), "an unknown kind");
        assert_eq!(options("4:10,5:13").unwrap(), [(4, 10), (5, 13)]);
        assert!(options("16:1").is_err(), "no such option");
    }
}
