//! The names players' classes go by in a scenario's or saved game's file.
//!
//! A player holds an upgraded record of each class (`player+0x878[class]`), and each has a name of
//! its own (`+0x4c`), empty for nearly all: a trigger's rename effect writes it
//! (`EESMEffect::SetObjectName_005ac64e`, `game::triggers::class_names`), and the file's players
//! chunk keeps it with the class's sixteen levels (`FUN_00627c45`, steps 2 and 3 of
//! `notes/scenario-players-format.md`), in a scenario as in a saved game. Of
//! the campaigns' files one, "We Band of Brothers", holds any: its Bretons, messenger and nobles.
//! The status box (006549c1) and the command panel's tips (00657ba4) show it in place of the
//! class's string.

use crate::help_text::GivenNames;
use scenario::persist::{self, Run};
use scenario::players_fields::Upgrade;

/// The names in the players chunk `chunk`, by player and class; none when it does not read.
pub fn read(chunk: &[u8]) -> GivenNames {
    let Ok(fields) = scenario::players_fields::read(chunk) else { return GivenNames::new() };
    let mut names = GivenNames::new();
    for (slot, player) in (0u8..).zip(fields.players.iter()) {
        for record in player.player.upgrades.upgrades.iter() {
            let name = crate::triggers::text(record.name);
            if let (false, Ok(class)) = (name.is_empty(), u16::try_from(record.class_id)) {
                names.insert((slot, class), name);
            }
        }
    }
    assert!(names.values().all(|n| !n.is_empty()), "names with letters");
    assert!(names.is_empty() || fields.players.count() > 0, "a player's");
    names
}

/// The names in the scenario or saved game at `path`; none when it does not read.
pub fn of_file(path: &std::path::Path) -> GivenNames {
    let Ok(file) = std::fs::read(path) else { return GivenNames::new() };
    let players = crate::original_saves::unpacked(&file, scenario::ChunkKind::Players);
    let names = players.map_or_else(|_| GivenNames::new(), |(chunk, _)| read(&chunk));
    assert!(names.len() <= 1 << 16, "a name a class of sixteen players at most");
    assert!(names.is_empty() || !file.is_empty(), "a file's");
    names
}

/// `slot`'s class record with its name out of `names`, or without one; as it stands when it is
/// the same, whatever letters it has.
fn renamed<'a>(mut record: Upgrade<'a>, slot: u8, names: &'a GivenNames) -> Upgrade<'a> {
    let asked = record.class_id;
    let class = u16::try_from(asked).ok();
    let name = class.and_then(|class| names.get(&(slot, class))).map_or("", String::as_str);
    let same = name == crate::triggers::text(record.name);
    if !same {
        record.name = name.as_bytes();
    }
    assert!(same || record.name.len() == name.len(), "the name given");
    assert!(record.class_id == asked, "the same class's record");
    record
}

/// The players chunk `chunk` with `names` in its class records, the rest as it was; the chunk
/// itself when its names are those already. A class the file lists no record for is left out
/// **[port]**, as its levels are (`game::original::save_players`).
pub fn write(chunk: Vec<u8>, names: &GivenNames) -> Result<Vec<u8>, String> {
    let told = |e: scenario::Error| format!("class names: {e:?}");
    if read(&chunk) == *names {
        return Ok(chunk);
    }
    let mut fields = scenario::players_fields::read(&chunk).map_err(told)?;
    let mut players: Vec<_> = fields.players.iter().collect();
    let mut records: Vec<Vec<_>> = Vec::with_capacity(players.len());
    for (slot, player) in (0u8..).zip(&players) {
        let named = |record| renamed(record, slot, names);
        records.push(player.player.upgrades.upgrades.iter().map(named).collect());
    }
    let size = |records: &Vec<_>| -> Result<usize, String> {
        let bytes: Result<Vec<u32>, _> = records.iter().map(persist::measure).collect();
        Ok(bytes.map_err(told)?.iter().map(|b| *b as usize).sum())
    };
    let mut buffers = Vec::with_capacity(records.len());
    for records in &records {
        buffers.push(vec![0u8; size(records)?]);
    }
    for ((player, records), buffer) in players.iter_mut().zip(&records).zip(&mut buffers) {
        player.player.upgrades.upgrades = Run::encode(records, buffer).map_err(told)?;
    }
    let sizes: Result<Vec<u32>, _> = players.iter().map(persist::measure).collect();
    let mut bytes = vec![0u8; sizes.map_err(told)?.iter().map(|b| *b as usize).sum()];
    fields.players = Run::encode(&players, &mut bytes).map_err(told)?;
    let length = scenario::players_fields::bytes(&fields).map_err(told)?;
    let mut out = vec![0u8; length as usize];
    scenario::players_fields::write(&fields, &mut out).map_err(told)?;
    assert_eq!(records.len(), players.len(), "a list a player");
    assert!(!out.is_empty(), "a players chunk has its header at least");
    assert_eq!(out.len(), length as usize, "as long as it was measured");
    assert!(read(&out).len() <= names.len(), "no name that was not given");
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::{of_file, read, write};

    /// The campaign file that names classes: its names are read for their players, written
    /// back they leave the chunk's bytes alone, and with one taken out and one put in the chunk
    /// holds just those, everything else in it the same.
    #[test]
    fn a_files_names_are_read_and_written() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let path = "game/campaigns/EETheBritish/scenarios/een1ve1s_we band of brothers.scn";
        let Ok(file) = std::fs::read(root.join(path)) else {
            eprintln!("no game data; skipping");
            return;
        };
        let names = of_file(&root.join(path));
        assert_eq!(names.len(), 8, "its eight");
        assert!(names.keys().all(|(owner, _)| [3, 4].contains(owner)), "two players' classes");
        let kind = scenario::ChunkKind::Players;
        let (chunk, _) = crate::original_saves::unpacked(&file, kind).unwrap();
        assert_eq!(write(chunk.clone(), &names).unwrap(), chunk, "the same names");
        let mut changed = names.clone();
        let (first, _) = changed.pop_first().unwrap();
        let fields = scenario::players_fields::read(&chunk).unwrap();
        let player = fields.players.iter().nth(1).unwrap().player;
        let record = player.upgrades.upgrades.iter().next().unwrap();
        let added = (1, u16::try_from(record.class_id).unwrap());
        changed.insert(added, "Old Guard".to_owned());
        let saved = write(chunk.clone(), &changed).unwrap();
        assert_eq!(read(&saved), changed, "the names given");
        assert!(!read(&saved).contains_key(&first), "and no other");
        let mut back = changed;
        back.remove(&added);
        back.insert(first, names[&first].clone());
        assert_eq!(write(saved, &back).unwrap(), chunk, "nothing else changed");
    }
}
