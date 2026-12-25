//! The computer players of a map the editor makes or fills.
//!
//! A new map's players past the first (`EEUIManager::StartScenarioEditor` 0065c75d) and those
//! that fill a loaded file's empty slots (`EEWorld::CreatePlaceholderPlayers_0052e329`) are
//! `EEComputerPlayer`s named "Computer" (string 0x7621), saved as kind 1 with their managers and
//! the attributes they think with. `scenario::blank` cannot write those, which come from the
//! user's `dbcpbehavior`, so it writes such a player as a person's kind; here each becomes the
//! computer player it is, before anything is edited. Left a person, it would stand idle in every
//! game played on the map (`game::world::World::computer_slots`).
//!
//! The first player is always the person, whatever its name (0065c75d makes it an `EEPlayer`). Of
//! those after it, one that [`super::filled`] just added is a computer player for certain. Another
//! is taken for one by its name together with its header block's CPU Only flag (`+0x36`), which
//! `scenario::blank::header` sets in every block and an occupied one has clear (0067d57f). No file
//! the original wrote holds a person named "Computer" (all 256 scenarios of the game's data and
//! campaigns, 2026-12-25). Two cases stay that nothing in the file tells apart **[port]**: a person
//! who is named "Computer" in a block that is CPU Only becomes a computer player, and one an
//! earlier version of the port wrote, whose CPU Only box was then cleared, stays a person.

use scenario::players_fields as fields;
use std::path::Path;

/// The name `scenario::blank` gives a computer player.
const NAME: &[u8] = b"Computer";
/// The words before the first player: how many, how many in use, the local one.
const HEAD_BYTES: usize = 12;
/// Room for one fresh computer player's lists.
const ROOM_BYTES: usize = 1 << 20;
/// The side of the map the computer players are made over, in tiles, and its terrain.
const SIDE: u32 = 64;

/// What tells a computer player written as a person from a person.
#[derive(Clone, Copy, Debug)]
pub(super) struct Told {
    /// The players the file itself holds: those past them were just added.
    pub held: u32,
    /// Which of the header's sixteen blocks are CPU Only; player `n` has block `n - 1`.
    pub computer_only: [bool; 16],
}

impl Told {
    /// Of the file `bytes` with its players chunk `players`.
    pub(super) fn of(bytes: &[u8], players: &[u8]) -> Result<Told, String> {
        let read = fields::read(players).map_err(|e| format!("players: {e:?}"))?;
        let computer_only = world_builder::scenario_game::free_blocks(bytes)?;
        let told = Told { held: read.players.count(), computer_only };
        assert!(told.held <= fields::PLAYERS_MAX, "a bounded chunk");
        assert!(!bytes.is_empty(), "a file");
        Ok(told)
    }

    /// Whether `player`, in `slot`, is a computer player written as a person.
    fn is_unmade(&self, slot: usize, player: &fields::Player<'_>) -> bool {
        // The world, and the person (0065c75d).
        if slot <= 1 {
            return false;
        }
        let added = slot >= self.held as usize;
        let only = self.computer_only.get(slot - 1).is_some_and(|only| *only);
        let named = player.kind == 0 && player.player.roster.name == NAME;
        let unmade = named && (added || only);
        assert!(!unmade || player.computer.is_none(), "no managers yet");
        assert!(!unmade || player.kind == 0, "written as a person");
        unmade
    }
}

/// The players chunk with every such player a computer player as its constructor leaves it
/// (`EEComputerPlayer::Initialize_00431697`); unchanged when it has none.
pub(super) fn made(chunk: Vec<u8>, told: &Told, root: &Path) -> Result<Vec<u8>, String> {
    let problem = |e: scenario::Error| format!("players: {e:?}");
    let read = fields::read(&chunk).map_err(problem)?;
    if !read.players.iter().enumerate().any(|(slot, p)| told.is_unmade(slot, &p)) {
        return Ok(chunk);
    }
    let mut simulation = crate::sim::Sim::load(root, &blank()?)?;
    let data = crate::sim::computer_data(root)?;
    let difficulty = simulation.difficulty();
    let world = simulation.world()?;
    let computers = crate::sim::computers_for((&world, &data), 0, difficulty);
    let mut out = chunk[..HEAD_BYTES].to_vec();
    let mut room = vec![0u8; ROOM_BYTES];
    for (slot, mut player) in read.players.iter().enumerate() {
        let mut managers = vec![0u8; ROOM_BYTES];
        if told.is_unmade(slot, &player) {
            let slot = u8::try_from(slot).map_err(|_| "players: too many".to_owned())?;
            let empty = scenario::persist::Field::blank();
            let record = computers.computer_record(&world, slot, (&empty, &mut managers));
            player.computer = record.map_err(problem)?;
            player.kind = u32::from(player.computer.is_some());
        }
        // A person's record is no longer than the chunk it came from.
        room.resize(chunk.len() + ROOM_BYTES, 0);
        let length = scenario::persist::write(&player, &mut room).map_err(problem)?;
        out.extend_from_slice(&room[..length as usize]);
    }
    let after = fields::read(&out).map_err(problem)?;
    assert_eq!(after.players.count(), read.players.count(), "every player kept");
    assert!(out.len() > chunk.len(), "managers added");
    Ok(out)
}

/// A flat scenario with a player in every slot, for a world to make the computer players in.
fn blank() -> Result<Vec<u8>, String> {
    let problem = |e: scenario::Error| format!("new players: {e:?}");
    let bytes = scenario::blank::scratch_bytes(SIDE, SIDE).map_err(problem)?;
    let mut scratch = vec![0u8; bytes as usize];
    let mut out = vec![0u8; scratch.len() * 2 + 4096];
    let map = ((SIDE, SIDE), crate::new_map::TERRAIN, 1);
    let length = scenario::blank::scenario(b"New Map", map, &|_, _| 0, &mut scratch, &mut out)
        .map_err(problem)?;
    out.truncate(length as usize);
    assert!(!out.is_empty(), "a file");
    assert!(out.len() == length as usize, "the whole file");
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A new map's players past the first become computer players that think with the user's
    /// attributes, switched as in the records the original's own files hold for the slots nobody
    /// uses; the world and the person stay, and a chunk already made is left alone.
    #[test]
    fn a_new_map_s_opponents_are_computer_players() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        if !root.join("game/data/db").exists() {
            eprintln!("no game data; skipping");
            return;
        }
        let mut chunk = vec![0u8; scenario::blank::players_bytes() as usize];
        let length = scenario::blank::players_chunk(2, &[], &mut chunk).unwrap();
        chunk.truncate(length as usize);
        let told = Told { held: scenario::blank::PLAYERS, computer_only: [true; 16] };
        let made_chunk = made(chunk, &told, &root).unwrap();
        let read = fields::read(&made_chunk).unwrap();
        let kinds: Vec<u32> = read.players.iter().map(|p| p.kind).collect();
        assert_eq!(kinds[..2], [0, 0], "the world and the person");
        assert!(kinds[2..].iter().all(|kind| *kind == 1), "computer players");
        assert_eq!(kinds.len(), scenario::blank::PLAYERS as usize);
        let summary = scenario::players::read(&made_chunk, &mut |_| {}, &mut |_| {}).unwrap();
        assert_eq!(summary.computer_players, scenario::blank::PLAYERS - 2, "as play reads it");
        let first = read.players.iter().nth(2).unwrap().computer.unwrap();
        assert_eq!((first.active, first.combat.groups.count()), (1, 0), "active, no groups");
        let again = made(made_chunk.clone(), &told, &root).unwrap();
        assert_eq!(again, made_chunk, "nothing left to make");
        let Some(file) = unused_slot(&root.join("game/campaigns")) else {
            eprintln!("no campaign scenario; the original's own record is not compared");
            return;
        };
        let theirs = fields::read(&file).unwrap().players.iter().last().unwrap();
        let theirs = theirs.computer.expect("a computer player in the last slot");
        // The attributes themselves differ: the campaigns were made with an older table.
        assert_eq!(first.tuning.flags, theirs.tuning.flags, "the AI's switches");
        assert_eq!((first.active, first.flags), (theirs.active, theirs.flags));
        // The other two are timers, less the clock the file was saved at.
        let town = |r: &scenario::computer_fields::Computer<'_>| r.civilization.words_f[0];
        assert_eq!(town(&first), town(&theirs), "no town to upgrade");
    }

    /// Player 1 is the person whatever its name. A player after it named "Computer" is a computer
    /// player when its block is CPU Only or the file did not hold it, and else a person of that
    /// name, as is one of another name in a CPU Only block.
    #[test]
    fn a_person_named_computer_stays_one() {
        let mut chunk = vec![0u8; scenario::blank::players_bytes() as usize];
        let length = scenario::blank::players_chunk(2, &[], &mut chunk).unwrap();
        chunk.truncate(length as usize);
        let read = fields::read(&chunk).unwrap();
        let mut player = read.players.iter().nth(2).unwrap();
        assert_eq!((player.kind, player.player.roster.name), (0, NAME), "as written");
        let every = Told { held: scenario::blank::PLAYERS, computer_only: [true; 16] };
        assert!(!every.is_unmade(0, &player), "the world");
        assert!(!every.is_unmade(1, &player), "the person");
        assert!((2..17).all(|slot| every.is_unmade(slot, &player)), "the opponents");
        let mut third = every;
        third.computer_only[2] = false;
        assert!(!third.is_unmade(3, &player), "an open block's person");
        assert!(third.is_unmade(2, &player) && third.is_unmade(4, &player), "no other's block");
        let added = Told { held: 3, computer_only: [false; 16] };
        assert!(!added.is_unmade(2, &player), "one the file held");
        assert!(added.is_unmade(3, &player), "one just added");
        player.player.roster.name = b"Somebody";
        assert!(!every.is_unmade(2, &player), "another name");
    }

    /// The players chunk of the first campaign scenario below `folder`, by path.
    fn unused_slot(folder: &Path) -> Option<Vec<u8>> {
        let mut folders = vec![folder.to_path_buf()];
        let mut files = Vec::new();
        while let Some(folder) = folders.pop() {
            for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    folders.push(path);
                } else if path.extension().is_some_and(|e| e == "scn") {
                    files.push(path);
                }
            }
        }
        files.sort();
        let bytes = std::fs::read(files.first()?).ok()?;
        super::super::chunk_body(&bytes, scenario::ChunkKind::Players).ok()
    }
}
