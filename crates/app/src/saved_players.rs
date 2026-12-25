//! What a saved game's players chunk takes beside the world (`World::write_players`,
//! `notes/saved-games-format.md` 6): each player's name, colour and civilization's name as the
//! game's set-up gave them, which the file it started from holds, or for a random map the
//! lobby; and the computer players, whose records write the attributes they think with.

use game::save_player::{Identity, Presentation};
use game::save_players::Seat;
use game::world::World;

/// What the set-up gave a player (`game::save_player::Identity`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Named {
    pub name: Vec<u8>,
    pub colour: [f32; 3],
    pub civilization: Vec<u8>,
}

/// The computer players a game runs, to make their records from (`crate::sim::computers_for`).
#[derive(Clone, Debug)]
pub struct Thinkers {
    pub data: crate::sim::ComputerData,
    /// The people's slots, one bit each.
    pub people: u32,
    pub difficulty: game::computer::Difficulty,
}

/// A person of a LAN game on a file, a scenario or a saved game: the lobby block they sit in
/// (its number and its kind), the world player it walks to
/// (`lockstep::original_lobby::file_players`) and their name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sitting {
    pub block: u8,
    pub kind: u32,
    pub player: u8,
    pub name: String,
}

impl Sitting {
    /// The name as the original's files hold it, one byte a character.
    pub fn bytes(&self) -> Vec<u8> {
        let narrow = |c: char| u8::try_from(u32::from(c)).unwrap_or(b'?');
        let bytes: Vec<u8> = self.name.chars().map(narrow).collect();
        assert_eq!(bytes.len(), self.name.chars().count(), "a byte a character");
        assert!(self.player >= 1, "the world is nobody's");
        bytes
    }
}

/// The players a save writes beside the world: the player this machine plays, a random map's
/// names, and the computer players.
#[derive(Clone, Debug, Default)]
pub struct Players {
    pub local: u8,
    /// The names, or none to take them from the file the game is written over.
    pub named: Option<Vec<Named>>,
    pub thinkers: Option<Thinkers>,
    /// The people of a LAN game on a file, whose names its players and its header's blocks take
    /// (`CreateGame` 0052599b, the walk at 00525fbd); none for any other game.
    pub sitting: Vec<Sitting>,
    /// This machine's player's purchase flags as of the last frame
    /// (`crate::civ_in_game::State::flags`).
    pub purchase_window: [u8; 2],
}

/// How often [`written`] doubles its room at most.
const DOUBLINGS_MAX: u32 = 6;

/// The names in the players chunk `chunk`, by slot.
pub fn of_chunk(chunk: &[u8]) -> Result<Vec<Named>, String> {
    let fields = scenario::players_fields::read(chunk).map_err(|e| format!("players: {e:?}"))?;
    let named: Vec<Named> = fields
        .players
        .iter()
        .map(|p| Named {
            name: p.player.roster.name.to_vec(),
            colour: p.player.roster.color,
            civilization: p.player.civilization_name.to_vec(),
        })
        .collect();
    assert_eq!(named.len(), fields.players.count() as usize, "a name a player");
    assert!(named.len() <= scenario::players_fields::PLAYERS_MAX as usize, "a bounded chunk");
    Ok(named)
}

/// A random map's players: the world, white (every one of the user's saves), then each player's
/// name from `labels` and its `colours`. A person's civilization has no name of its own there
/// (every one of the user's saves); a computer player's is its nation's, the record's.
pub fn of_set_up(
    world: &World<'_>,
    labels: &crate::sim::Labels,
    colours: &[[f32; 3]],
    people: u32,
) -> Vec<Named> {
    let bytes = |text: &str| -> Vec<u8> {
        text.chars().map(|c| u8::try_from(u32::from(c)).unwrap_or(b'?')).collect()
    };
    let mut named =
        vec![Named { name: b"World".to_vec(), colour: [1.0; 3], civilization: Vec::new() }];
    for slot in 1..world.players_in_use().min(world.player_count()) {
        let computer = people >> slot & 1 == 0;
        let nation = world.civilizations().record(slot).name().to_vec();
        named.push(Named {
            name: labels.get(&slot).map_or_else(Vec::new, |l| bytes(&l.0)),
            colour: colours.get(usize::from(slot) - 1).copied().unwrap_or([1.0; 3]),
            civilization: if computer { nation } else { Vec::new() },
        });
    }
    assert!(!named.is_empty(), "the world at least");
    assert!(people & 1 == 0, "no person plays the world");
    assert!(named.len() <= usize::from(world.player_count()), "a name a player");
    named
}

/// The players chunk of `world` from the world alone, its players named as `players` says or as
/// the chunk `file` of the file the game is written over holds them.
pub fn written(world: &World<'_>, file: &[u8], players: &Players) -> Result<Vec<u8>, String> {
    let mut held = match &players.named {
        Some(named) => named.to_vec(),
        None => of_chunk(file)?,
    };
    for person in &players.sitting {
        if let Some(named) = held.get_mut(usize::from(person.player)) {
            named.name = person.bytes();
        }
    }
    let in_use = usize::from(world.players_in_use().min(world.player_count()));
    assert!(in_use > usize::from(players.local), "this machine's player plays");
    let blank = Named::default();
    let seats: Vec<Seat<'_>> = (0..in_use)
        .map(|slot| {
            let named = held.get(slot).unwrap_or(&blank);
            let identity = Identity {
                name: &named.name,
                color: named.colour,
                civilization_name: &named.civilization,
            };
            // Another's purchase is done with on this machine once it is bought (`+0xb45` and
            // `+0xb46`, set as the purchase runs, 004b538b). The original also sets the others'
            // `+0xb45` as the time to buy runs out (004b4f9c), which nothing reads of another's.
            let bought = u8::try_from(slot).is_ok_and(|s| world.civilizations().bought(s));
            let own = slot == usize::from(players.local);
            let window = if own { players.purchase_window } else { [u8::from(bought); 2] };
            let shown = Presentation { purchase_window: window, ..Presentation::INITIAL };
            Seat { identity, shown }
        })
        .collect();
    let computers = players
        .thinkers
        .as_ref()
        .map(|t| crate::sim::computers_for((world, &t.data), t.people, t.difficulty));
    let mut room = (1usize << 22) + world.units().len() * 1024;
    for _ in 0..=DOUBLINGS_MAX {
        let (mut lists, mut out) = (vec![0u8; room], vec![0u8; room]);
        let given = (&seats[..], players.local);
        match world.write_players(computers.as_ref(), given, &mut lists, &mut out) {
            Ok(length) => {
                out.truncate(length as usize);
                assert_eq!(out.len(), length as usize, "the whole chunk");
                return Ok(out);
            }
            Err(scenario::Error::OutputSmall) => room *= 2,
            Err(error) => return Err(format!("players: {error:?}")),
        }
    }
    assert!(room > 1 << 22, "the room only grew");
    Err(format!("players: more than {} bytes", room / 2))
}
