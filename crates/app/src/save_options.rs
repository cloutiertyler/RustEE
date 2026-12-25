//! The game options and the machine's words a saved game's header holds, as the original's
//! `BuildSavedGameDescription_005404a1` fills `EEPSaveGameHeader`: the world's copy of the
//! game's options (`DAT_00918410`, through `EEGameOptions::Save` 00525538 and
//! `EEGameOptionsPlayer::Save` 005248d5), the players in use (`+0x4e8`, `DAT_00918e8c`) and the
//! machine's clock (`+0x4ec`, `TMGetTime` through `WriteSaveGame` 0054086a). A random map's
//! file has no options of its own, so they are built from the game's set-up ([`Fresh`]);
//! every game's header then has its out players' blocks marked and its two words its own
//! ([`optioned`]). `notes/saved-games-format.md` 2 has the fields.

use crate::lobby_messages::Check;
use crate::setup::{Kind, Settings};
use scenario::header::{GameOptions, OptionsPlayer};

/// The blocks the options hold (`EEGameOptions`: sixteen of 0x38 bytes).
const BLOCKS: usize = scenario::PLAYER_SLOTS as usize;
const _: () = assert!(BLOCKS >= crate::setup::SLOTS, "a block a slot");

/// A block's kind (`+0`): a computer, a person, a person who watches or is out, an open block
/// and a closed one (`lockstep::original_lobby`'s block kinds).
const KIND_COMPUTER: u32 = 0;
const KIND_HUMAN: u32 = 1;
const KIND_OUT: u32 = 2;
const KIND_OPEN: u32 = 3;
const KIND_CLOSED: u32 = 4;

/// What a random map's saved game takes from the game's set-up, beside its map's making.
#[derive(Clone, Debug)]
pub struct Fresh {
    pub settings: Settings,
    /// The slot this machine plays or watches from: its block is the local one (`+0x34`),
    /// which each machine sets for its own.
    pub own: Option<u8>,
    /// Whether the game is a network game (`+0x408`, `DAT_00918c24`).
    pub network: bool,
    /// The starting epoch every player started in: a random one's draw, which the world's
    /// options hold in place of the lobby's 14 (`game::agreed::Terms::epochs`).
    pub starting_epoch: u8,
    /// Each player's colour, player 1's first, as its record holds it (`+0x480`).
    pub colours: Vec<[f32; 3]>,
    /// The same colours' places in the colour table, which the blocks hold.
    pub colour_indices: Vec<u8>,
    pub map: crate::original_map::Generated,
}

/// Block `slot`'s kind for a set-up slot's.
fn kind(kind: Kind) -> u32 {
    let word = match kind {
        Kind::Computer => KIND_COMPUTER,
        Kind::Human => KIND_HUMAN,
        Kind::Observer => KIND_OUT,
        Kind::Open => KIND_OPEN,
        Kind::Closed => KIND_CLOSED,
    };
    assert!(word <= KIND_CLOSED, "a block's kind");
    assert_eq!(word == KIND_HUMAN || word == KIND_OUT, kind.person(), "a person's block");
    word
}

/// The options of `fresh`'s game with each person's `names` by slot, as the world's copy of
/// them stands when the game starts. A slot's block holds its kind, its person's name, its
/// index, colour, team and starting citizens (`+0x20` to `+0x2c`), and whether it is this
/// machine's, ready (each person of a network game, nobody in a game alone) and free (`+0x34` to
/// `+0x36`); a free block (open or closed) has no team or
/// citizens, and the blocks past the set-up's slots are closed. A new game's set-up then gives
/// block `p - 1` world player `p`'s colour, whatever seat the block holds (`SetUpGame`
/// 0052e7c8, while the state's `+0x4e8` is 0 and its `+0x4ec` below 0x99, which only a loaded
/// saved game changes): the lobby leaves a computer's colour 0. The lobby's ping grade
/// (`+0x1c`) is not kept by the set-up, so it is 0 **[gap: the original writes the joiner's
/// grade, 0.2 in some of the user's saves]**. The words are the speed, the game type (a random
/// map), the variant, the size, the starting and ending epochs, the resources, the population
/// limit, the wonders and the difficulty; the flags victory, locked teams and speed, the
/// revealed map, cheat codes, recording, custom civilizations and the network game.
pub fn options<'a>(fresh: &Fresh, names: &'a [Vec<u8>; BLOCKS]) -> GameOptions<'a> {
    let settings = &fresh.settings;
    let extras = &settings.extras;
    let mut players: [OptionsPlayer<'a>; BLOCKS] = core::array::from_fn(|at| {
        let index = u32::try_from(at).expect("sixteen blocks");
        let Some(slot) = settings.slots.get(at) else {
            let flags = [0, 0, 1];
            return OptionsPlayer {
                word_0: KIND_CLOSED,
                name: b"",
                float_1c: 0.0,
                words: [index, 0, 0, 0],
                flags,
            };
        };
        let seated = slot.kind.seated();
        let local = u8::from(fresh.own == u8::try_from(at).ok());
        let ready = u8::from(slot.kind.person() && extras.ready[at]);
        let (team, citizens) =
            if seated { (u32::from(slot.team), u32::from(extras.citizens[at])) } else { (0, 0) };
        OptionsPlayer {
            word_0: kind(slot.kind),
            name: if slot.kind.person() { &names[at] } else { b"" },
            float_1c: 0.0,
            words: [index, u32::from(slot.colour), team, citizens],
            flags: [local, ready, u8::from(!seated)],
        }
    });
    assert!(fresh.colour_indices.len() <= BLOCKS, "a block a player");
    for (block, colour) in players.iter_mut().zip(&fresh.colour_indices) {
        block.words[1] = u32::from(*colour);
    }
    let check = |check: Check| u8::from(extras.checks[check.index()]);
    let options = GameOptions {
        players,
        words: [
            u32::from(settings.speed),
            0,
            u32::from(settings.variant),
            u32::from(settings.map_size),
            u32::from(fresh.starting_epoch),
            u32::from(settings.epoch_end),
            u32::from(settings.resources),
            settings.population_limit,
            u32::from(settings.wonders),
            u32::from(settings.difficulty),
        ],
        flags: [
            u8::from(settings.victory),
            check(Check::LockTeams),
            check(Check::LockSpeed),
            check(Check::RevealMap),
            check(Check::CheatCodes),
            u8::from(extras.record_games),
            check(Check::TeamIslands),
            u8::from(fresh.network),
        ],
        strings: [b"", b""],
        word_3fc: 0,
        flag_409: 0,
        last: Some(b""),
    };
    assert!(fresh.starting_epoch < 14, "a drawn epoch, never the lobby's random");
    assert!(options.players.iter().filter(|p| p.flags[0] == 1).count() <= 1, "one machine's");
    options
}

/// `file`, a saved game just written for `world`, with its header's options and words as the
/// original's: a random map's built from its set-up (`fresh`) with the people's names from the
/// players chunk; for a LAN game on a file, the kind and name of each lobby block with a person
/// (`sitting`) in the file's block of the same number, the rest of that block the file's
/// (`CreateGame` 0052599b, 00526051 to 00526084), without which a scenario's saved game has
/// nobody to seat; the block of each world player out of the game marked out, kind 2, as
/// `FUN_00531233` does when `MarkPlayerOut` (0052e2b7) puts player `p` out, rewriting block
/// `p − 1` (`DAT_009183d8 + 0x38·p`: the world's options start at `DAT_00918410`) whatever seat
/// it holds; the players in use (`+0x4e8`); and this machine's `clock` in milliseconds
/// (`+0x4ec`), at least the camera chunk's minimum.
pub fn optioned(
    file: &[u8],
    world: &game::world::World<'_>,
    (fresh, sitting): (Option<&Fresh>, &[crate::saved_players::Sitting]),
    clock: u32,
) -> Result<Vec<u8>, String> {
    assert!(fresh.is_none() || sitting.is_empty(), "a random map's blocks are its set-up's");
    let seated: Vec<(usize, u32, Vec<u8>)> =
        sitting.iter().map(|s| (usize::from(s.block), s.kind, s.bytes())).collect();
    let (chunk, _) = crate::original_saves::unpacked(file, scenario::ChunkKind::Players)?;
    let mut held: Vec<(u32, Vec<u8>)> = Vec::new();
    let mut each = |p: scenario::players::Player<'_>| held.push((p.index, p.name.to_vec()));
    let summary = scenario::players::read(&chunk, &mut each, &mut |_| {})
        .map_err(|e| format!("players: {e:?}"))?;
    let parsed = scenario::Scenario::parse(file).map_err(|e| format!("saved game: {e:?}"))?;
    let mut header =
        scenario::header::read(parsed.header_bytes).map_err(|e| format!("header: {e:?}"))?;
    let names: [Vec<u8>; BLOCKS] = core::array::from_fn(|at| {
        let player =
            fresh.and_then(|f| crate::setup::world_player(&f.settings, u8::try_from(at).ok()?));
        let named = held.iter().find(|(index, _)| Some(*index) == player.map(u32::from));
        named.map_or_else(Vec::new, |(_, name)| name.clone())
    });
    if let Some(fresh) = fresh {
        header.options = options(fresh, &names);
    }
    for (block, kind, name) in &seated {
        header.options.players[*block].word_0 = *kind;
        header.options.players[*block].name = name;
    }
    for player in 1..summary.players_in_use.min(u32::try_from(BLOCKS).expect("sixteen") + 1) {
        let state = u8::try_from(player).ok().and_then(|p| world.player(p));
        if state.is_some_and(|p| p.defeated || p.won) {
            header.options.players[(player - 1) as usize].word_0 = KIND_OUT;
        }
    }
    header.word_4e8 = summary.players_in_use;
    header.word_4ec = clock;
    let mut bytes = vec![0u8; parsed.header_bytes.len() + 4096];
    let length =
        scenario::header::write(&header, &mut bytes).map_err(|e| format!("header: {e:?}"))?;
    bytes.truncate(length as usize);
    let mut written = vec![0u8; file.len() + bytes.len()];
    let length = scenario::replace_header(file, &bytes, &mut written)
        .map_err(|e| format!("saved game: {e:?}"))?;
    written.truncate(length as usize);
    assert!(scenario::Scenario::parse(&written).is_ok(), "the file reads back");
    Ok(written)
}

/// The set-up and making of `skirmish`, a random map game, which this machine plays from the
/// world player `own` (a network game's when `network`), drawn with `shading`.
pub fn fresh_of(
    skirmish: &crate::skirmish::Skirmish,
    shading: &crate::scene::Shading,
    own: u8,
    network: bool,
) -> Fresh {
    let settings = skirmish.settings.clone();
    let slots = 0..u8::try_from(settings.slots.len()).expect("sixteen slots");
    let own = slots.into_iter().find(|s| crate::setup::world_player(&settings, *s) == Some(own));
    let made = &skirmish.map;
    let map = crate::original_map::Generated {
        shown: made.shown.clone(),
        started: made.terrains.clone(),
        corners: made.corners.clone(),
        default_terrain: made.default_terrain,
        characteristics: made.characteristics,
        cliff_record: made.cliff_record,
        mesh_seed: shading.seed,
        runs: shading.runs.clone(),
        water: shading.water,
    };
    let starting_epoch = skirmish.terms.epochs.0;
    assert!(starting_epoch < 14, "a drawn epoch");
    assert_eq!(map.shown.len(), map.started.len(), "an entry a tile");
    let colours = skirmish.players.iter().map(|p| p.colour).collect();
    let colour_indices = skirmish.players.iter().map(|p| p.colour_index).collect();
    Fresh { settings, own, network, starting_epoch, colours, colour_indices, map }
}

#[cfg(test)]
mod tests {
    use crate::setup::{Extras, Kind, Settings, Slot};
    use scenario::header::GameOptions;

    /// The set-up a random map's saved game describes: each slot's kind (a block marked out,
    /// kind 2, read as a person), a person's colour and the team, the starting citizens and ready flags, the
    /// local block, and the options' words and flags. The inverse of [`super::options`] for the
    /// fields the set-up holds.
    fn set_up(options: &GameOptions<'_>) -> (Settings, Option<u8>, bool) {
        let mut extras = Extras::default();
        let slots = core::array::from_fn(|at| {
            let block = &options.players[at];
            let kind = match block.word_0 {
                0 => Kind::Computer,
                1 | 2 => Kind::Human,
                3 => Kind::Open,
                _ => Kind::Closed,
            };
            extras.citizens[at] = u8::try_from(block.words[3]).unwrap();
            extras.ready[at] = block.flags[1] == 1;
            // The lobby gives a computer and an empty block no colour.
            let colour = if kind == Kind::Human { block.words[1] } else { 0 };
            let team = block.words[2];
            Slot {
                kind,
                civilization: 0,
                colour: u8::try_from(colour).unwrap(),
                team: u8::try_from(team).unwrap(),
            }
        });
        use crate::lobby_messages::Check;
        let flags = options.flags;
        for (check, flag) in [
            (Check::LockTeams, flags[1]),
            (Check::LockSpeed, flags[2]),
            (Check::RevealMap, flags[3]),
            (Check::CheatCodes, flags[4]),
            (Check::TeamIslands, flags[6]),
        ] {
            extras.checks[check.index()] = flag == 1;
        }
        extras.record_games = flags[5] == 1;
        let word = |at: usize| u8::try_from(options.words[at]).unwrap();
        let settings = Settings {
            slots,
            map_type: 0,
            map_size: word(3),
            epoch_start: word(4),
            epoch_end: word(5),
            resources: word(6),
            victory: flags[0] == 1,
            wonders: word(8),
            population_limit: options.words[7],
            variant: word(2),
            difficulty: word(9),
            speed: word(0),
            seed: 0,
            extras,
        };
        let own = options.players.iter().position(|p| p.flags[0] == 1);
        (settings, own.map(|o| u8::try_from(o).unwrap()), flags[7] == 1)
    }

    /// Each of the user's random-map saves (the original's, and NeoEE's of games with the
    /// port) holds the options [`super::options`] builds from the set-up it describes, field
    /// for field, with the blocks of the players the save's world has put out marked out as
    /// [`super::optioned`] marks them: a check that every field is placed and filled as the
    /// original fills it. The colours come from another part of the file, the players chunk's
    /// records, through the colour table. The ping grade (`+0x1c`) is the one field the set-up
    /// does not keep. The port's own saves of 2026-12-23, from before it wrote the players'
    /// colours and closed the open seats, are left out. Skipped without the user's saves.
    #[test]
    fn random_map_saves_hold_the_options_their_set_up_gives() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let Ok(folders) = std::fs::read_dir(root.join("game/saves")) else {
            eprintln!("no saves; skipping");
            return;
        };
        let mut paths: Vec<_> = folders
            .flatten()
            .filter_map(|f| std::fs::read_dir(f.path()).ok())
            .flat_map(|files| files.flatten().map(|f| f.path()))
            .filter(|p| p.extension().is_some_and(|e| e == "ees"))
            .collect();
        paths.sort();
        paths.retain(|p| !p.components().any(|c| c.as_os_str() == "playtest-pumpkins"));
        let Ok(table) = crate::skirmish::colour_table(&root) else {
            eprintln!("no colour table; skipping");
            return;
        };
        let mut compared = 0;
        let mut computers_coloured = 0;
        for path in &paths {
            let bytes = std::fs::read(path).unwrap();
            let parsed = scenario::Scenario::parse(&bytes).unwrap();
            let header = scenario::header::read(parsed.header_bytes).unwrap();
            if header.options.words[1] != 0 {
                continue;
            }
            let (settings, own, network) = set_up(&header.options);
            let map = crate::original_map::Generated {
                shown: Vec::new(),
                started: Vec::new(),
                corners: Vec::new(),
                default_terrain: 2,
                characteristics: 0,
                cliff_record: None,
                mesh_seed: 0,
                runs: Vec::new(),
                water: None,
            };
            let starting_epoch = u8::try_from(header.options.words[4]).unwrap();
            let (chunk, _) =
                crate::original_saves::unpacked(&bytes, scenario::ChunkKind::Players).unwrap();
            let mut colours = Vec::new();
            let mut each = |p: scenario::players::Player<'_>| colours.push((p.index, p.color));
            let summary = scenario::players::read(&chunk, &mut each, &mut |_| {}).unwrap();
            colours.retain(|(index, _)| *index > 0 && *index < summary.players_in_use);
            colours.sort_by_key(|(index, _)| *index);
            let colours: Vec<[f32; 3]> = colours.into_iter().map(|(_, colour)| colour).collect();
            let colour_indices: Vec<u8> =
                colours.iter().map(|c| crate::skirmish::colour_index(&table, *c)).collect();
            computers_coloured += (header.options.players.iter().zip(&colour_indices))
                .filter(|(block, colour)| block.word_0 == super::KIND_COMPUTER && **colour != 0)
                .count();
            let fresh = super::Fresh {
                settings,
                own,
                network,
                starting_epoch,
                colours,
                colour_indices,
                map,
            };
            let names = core::array::from_fn(|at| header.options.players[at].name.to_vec());
            let mut built = super::options(&fresh, &names);
            for (block, theirs) in built.players.iter_mut().zip(&header.options.players) {
                // Marked out in play: the set-up read it as a person.
                if theirs.word_0 == super::KIND_OUT {
                    block.word_0 = super::KIND_OUT;
                }
                block.float_1c = theirs.float_1c;
            }
            let name = path.display();
            for (at, (ours, theirs)) in
                built.players.iter().zip(&header.options.players).enumerate()
            {
                assert_eq!(ours, theirs, "{name}: block {at}");
            }
            assert_eq!(built.words, header.options.words, "{name}: the words");
            assert_eq!(built.flags, header.options.flags, "{name}: the flags");
            assert_eq!(built, header.options, "{name}: the rest");
            compared += 1;
        }
        assert!(compared > 0 || paths.is_empty(), "the random maps among the saves");
        assert!(computers_coloured > 0 || compared == 0, "computers with colours of their own");
    }
}
