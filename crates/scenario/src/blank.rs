//! A new, blank scenario: a flat map of one terrain and players who own nothing, as the
//! scenario editor's "new map" starts from (`notes/scenario-players-format.md`, "A new map").
//!
//! The file holds the header, the map chunk and the players chunk, every chunk packed. That is
//! what this port's readers and the simulation load a scenario from. The original's own new
//! maps also carry the camera, trigger, world and other chunks, which are not written here
//! **[gap: whether the original loads a file without them is untested]**.

use crate::{ChunkKind, Error, index, map};

/// The players a tile records data for, and the players a new scenario holds: the diplomacy
/// table's slots, as in every campaign file.
pub const PLAYERS: u32 = crate::players::DIPLOMACY_SLOTS;
/// The bytes a blank header needs at most: its strings are short and fixed.
pub const HEADER_BYTES_MAX: u32 = 2048;
/// The format version written, the one every campaign file has.
pub const MINOR: u32 = 231;
/// The bytes one blank player takes in the players chunk, its name aside.
const PLAYER_BYTES: u32 = 1024;

/// Writes little-endian values into a caller's buffer, failing when it is full.
struct Writer<'a> {
    bytes: &'a mut [u8],
    at: u32,
}

impl Writer<'_> {
    fn put(&mut self, value: &[u8]) -> Result<(), Error> {
        let length = u32::try_from(value.len()).map_err(|_| Error::TooLarge)?;
        let end = self.at.checked_add(length).ok_or(Error::TooLarge)?;
        let target = self.bytes.get_mut(index(self.at)..index(end)).ok_or(Error::OutputSmall)?;
        target.copy_from_slice(value);
        assert_eq!(target, value, "copied");
        self.at = end;
        assert!(index(self.at) <= self.bytes.len(), "inside the buffer");
        Ok(())
    }

    fn word(&mut self, value: u32) -> Result<(), Error> {
        let before = self.at;
        self.put(&value.to_le_bytes())?;
        assert_eq!(self.at, before + 4, "a word");
        assert_eq!(self.bytes[index(before)..index(self.at)], value.to_le_bytes(), "the value");
        Ok(())
    }

    fn words(&mut self, count: u32, value: u32) -> Result<(), Error> {
        assert!(count <= 1024, "a short run");
        let before = self.at;
        for _ in 0..count {
            self.word(value)?;
        }
        assert_eq!(self.at - before, 4 * count, "a word each");
        Ok(())
    }

    /// A `UString` as `UString::Save` writes it: the length with the NUL, the bytes, the NUL.
    fn string(&mut self, text: &[u8]) -> Result<(), Error> {
        assert!(!text.contains(&0), "a NUL ends the string");
        let length = u32::try_from(text.len() + 1).map_err(|_| Error::TooLarge)?;
        self.word(length)?;
        self.put(text)?;
        self.put(&[0])?;
        assert!(self.at >= 5, "a length and a NUL at least");
        Ok(())
    }

    /// A civilization as `EECivilization::Save` (00521df2) writes it: the count of power codes
    /// and each code widened to a word (slot `0x94`), the points available (`+0x34`) and earned
    /// (`+0x38`), the two flag bytes (`+0x3c`, `+0x3d`, slot `0x74`), then the name. The
    /// reader is `players_fields::Civilization`.
    fn civilization(
        &mut self,
        powers: &[u16],
        points: (u32, u32),
        flags: [u8; 2],
        name: &[u8],
    ) -> Result<(), Error> {
        let before = self.at;
        self.word(u32::try_from(powers.len()).map_err(|_| Error::TooLarge)?)?;
        for code in powers {
            self.word(u32::from(*code))?;
        }
        self.word(points.0)?;
        self.word(points.1)?;
        self.put(&flags)?;
        self.string(name)?;
        assert!(self.at - before >= 4 * 3 + 2 + 5, "the fixed fields at least");
        assert!(powers.len() <= 1024, "a bounded list");
        Ok(())
    }
}

/// The bytes [`map_chunk`] writes for a map with these sides.
pub fn map_bytes(side_a: u32, side_b: u32) -> Result<u32, Error> {
    let (tiles, vertices) = map::cell_counts(side_a, side_b)?;
    let tile_bytes = 4 + PLAYERS.div_ceil(2) * 4 + 4;
    let bytes = 12 + tiles * (tile_bytes + 2) + 8 + vertices * 5 + 16;
    assert!(bytes > tiles * tile_bytes, "the tiles and more");
    assert_eq!(tile_bytes, 44, "a height, nine words of player data and an object count");
    assert!(vertices > tiles, "a mesh has more vertices than tiles");
    Ok(bytes)
}

/// Writes a flat map chunk (`RTSMap::Save`, `GETerrainMesh::Save`, `EEMap::Save`): every tile
/// and vertex at height 0 (sea level), every tile of terrain `terrain` with no water byte,
/// tiles recording [`PLAYERS`] players and no objects, vertex `(x, y)` with colour byte
/// `shade(x, y)`, then the mesh seed, `terrain` as the map's default terrain, a zero word and
/// cliff set 0, as the campaign maps hold them. Returns the bytes written.
pub fn map_chunk(
    (side_a, side_b): (u32, u32),
    terrain: u8,
    seed: u32,
    shade: &dyn Fn(u32, u32) -> u8,
    out: &mut [u8],
) -> Result<u32, Error> {
    let needed = map_bytes(side_a, side_b)?;
    let mut writer =
        Writer { bytes: out.get_mut(..index(needed)).ok_or(Error::OutputSmall)?, at: 0 };
    for side in [side_a, side_b] {
        writer.word(side)?;
    }
    writer.word(PLAYERS)?;
    let (tiles, _) = map::cell_counts(side_a, side_b)?;
    // Per tile: the lowest corner's height, the players' words, no objects.
    for _ in 0..tiles {
        writer.words(1 + PLAYERS.div_ceil(2) + 1, 0)?;
    }
    for side in [side_a, side_b] {
        writer.word(side)?;
    }
    for _ in 0..tiles {
        writer.put(&[terrain, 0])?;
    }
    let mut failed = None;
    map::walk_cells(side_a, side_b, true, &mut |x, y| {
        let wrote = writer.put(&0.0f32.to_le_bytes()).and_then(|()| writer.put(&[shade(x, y)]));
        failed = failed.or(wrote.err());
    });
    if let Some(error) = failed {
        return Err(error);
    }
    for word in [seed, u32::from(terrain), 0, 0] {
        writer.word(word)?;
    }
    assert_eq!(writer.at, needed, "the size worked out");
    let parsed = map::Map::parse(&out[..index(needed)])?;
    assert_eq!((parsed.side_a, parsed.side_b, parsed.mesh_seed), (side_a, side_b, seed));
    assert_eq!(parsed.default_terrain, u32::from(terrain), "the default terrain");
    assert_eq!(parsed.cliff_set, 0, "cliff set 0, as in the campaigns");
    Ok(needed)
}

/// The bytes [`players_chunk`] needs at most.
pub fn players_bytes() -> u32 {
    const _: () = assert!(PLAYERS * PLAYER_BYTES < 1 << 20, "a small chunk");
    const _: () = assert!(PLAYER_BYTES > 4 * (crate::players::UNIT_BUCKETS + 1), "the buckets fit");
    12 + PLAYERS * PLAYER_BYTES
}

/// Writes a players chunk of [`PLAYERS`] players, `in_use` of them in use with the world
/// (`in_use` at least 2: the world and one player), each an `EEPlayer` that owns nothing: no
/// upgrades, no tech tree, an empty stockpile of seven slots, at war with every other player
/// but the world, and every list empty. Player 0 is "World", player 1 "Human" and the others
/// "Computer", as the game the original starts its editor on names them (strings 0x5048 and
/// 0x7621, `EEUIManager::StartScenarioEditor` 0065c75d). `colours` holds the players' from player
/// 1 on, the colour table's first sixteen there; a player past them, and the world, is grey.
/// Returns the bytes written.
pub fn players_chunk(in_use: u32, colours: &[[f32; 3]], out: &mut [u8]) -> Result<u32, Error> {
    if !(2..=PLAYERS).contains(&in_use) {
        return Err(Error::Malformed);
    }
    let mut writer = Writer { bytes: out, at: 0 };
    // The player count, the players in use, and the local player (1 in every file).
    for word in [PLAYERS, in_use, 1] {
        writer.word(word)?;
    }
    for player in 0..PLAYERS {
        let colour = player.checked_sub(1).and_then(|at| colours.get(index(at)));
        blank_player(&mut writer, player, *colour.unwrap_or(&GREY), 0)?;
    }
    let length = writer.at;
    let mut found = 0u32;
    let summary = crate::players::read(&out[..index(length)], &mut |_| found += 1, &mut |_| {})?;
    assert_eq!((summary.players, found), (PLAYERS, PLAYERS), "every player reads back");
    assert_eq!(summary.simple_units + summary.complex_units, 0, "no units");
    assert_eq!(summary.players_in_use, in_use, "the players in use read back");
    assert!(length <= players_bytes(), "within the stated bound");
    Ok(length)
}

/// The amount a filled slot's player has of each resource (`SetResourceStockpiles_0055b8bb`).
const FILLED_STOCK: u32 = 999_999;
/// The stockpile's first slots, which hold no resource (`+0xaf0`, `+0xaf4`).
const STOCKPILE_UNUSED: u32 = 2;
const _: () = assert!(STOCKPILE_UNUSED < crate::players::STOCKPILE_SLOTS);

/// The bytes [`fill_players`] needs at most for `chunk`.
pub fn filled_bytes(chunk: &[u8]) -> Result<u32, Error> {
    let given = u32::try_from(chunk.len()).map_err(|_| Error::TooLarge)?;
    let bytes = given.checked_add(players_bytes()).ok_or(Error::TooLarge)?;
    assert!(bytes > given, "room for players");
    assert!(bytes >= players_bytes(), "room for every player");
    Ok(bytes)
}

/// Writes `chunk` with its missing players up to [`PLAYERS`] added, as the editor fills a loaded
/// file's empty slots (`EEWorld::CreatePlaceholderPlayers_0052e329`): each a "Computer"
/// (string 0x7621) in the first of the `colours` (the table's first seventeen) no player has
/// yet, with 999999 of every resource. The players in use stay as they were. As a new map's
/// ([`players_chunk`]), each is written as a person's kind, where the original makes an
/// `EEComputerPlayer`, whose attributes only the user's database has: the editor makes it one
/// (`app::editor::computer_seats`). Returns the bytes written, or none when no slot is empty.
pub fn fill_players(
    chunk: &[u8],
    colours: &[[f32; 3]],
    out: &mut [u8],
) -> Result<Option<u32>, Error> {
    let mut taken = [false; PLAYERS as usize];
    let before = crate::players::read(
        chunk,
        &mut |p| {
            let same = colours.iter().take(taken.len()).position(|c| *c == p.color);
            if let Some(at) = same {
                taken[at] = true;
            }
        },
        &mut |_| {},
    )?;
    if before.players >= PLAYERS {
        return Ok(None);
    }
    let mut writer = Writer { bytes: out, at: 0 };
    writer.put(chunk)?;
    for player in before.players..PLAYERS {
        let free = (0..colours.len().min(taken.len())).find(|at| !taken[*at]);
        let colour = free.map_or(GREY, |at| {
            taken[at] = true;
            colours[at]
        });
        blank_player(&mut writer, player, colour, FILLED_STOCK)?;
    }
    let length = writer.at;
    out[..4].copy_from_slice(&PLAYERS.to_le_bytes());
    let after = crate::players::read(&out[..index(length)], &mut |_| {}, &mut |_| {})?;
    assert_eq!(after.players, PLAYERS, "every slot filled");
    assert_eq!(after.players_in_use, before.players_in_use, "no more in use");
    assert_eq!(after.complex_units, before.complex_units, "no unit added");
    Ok(Some(length))
}

/// The colour of a player given none.
const GREY: [f32; 3] = [0.5; 3];

/// One `EEPlayer::Save` with nothing in it but `stock` of every resource, of `colour`, steps as
/// numbered in the note.
fn blank_player(
    writer: &mut Writer<'_>,
    player: u32,
    colour: [f32; 3],
    stock: u32,
) -> Result<(), Error> {
    assert!(colour.iter().all(|part| part.is_finite()), "a colour");
    assert!(player < PLAYERS, "a slot of the diplomacy table");
    let before = writer.at;
    // Kind 0 (EEPlayer); 1: ten words; 2-3: no upgrades and the unused 16.
    writer.word(0)?;
    writer.words(10, 0)?;
    writer.word(0)?;
    writer.word(16)?;
    // 4: RTSPlayer: two flags, the next unit serial, the number, the colour, the name, no units.
    writer.put(&[0, 0])?;
    writer.word(0)?;
    writer.word(player)?;
    for part in colour {
        writer.word(part.to_bits())?;
    }
    writer.string(player_name(player))?;
    writer.words(1 + crate::players::UNIT_BUCKETS, 0)?;
    writer.put(&[0])?;
    // 5-7: the goal counter, no tech tree, a word, the seven-slot stockpile: slots 0 and 1 hold
    // no resource and stay as the new player has them, and `SetResourceStockpiles_0055b8bb`
    // sets the five of the resources, `+0xaf8` to `+0xb08`.
    writer.word(0)?;
    writer.put(&[0])?;
    writer.word(0)?;
    writer.word(crate::players::STOCKPILE_SLOTS)?;
    writer.words(STOCKPILE_UNUSED, 0)?;
    writer.words(crate::players::STOCKPILE_SLOTS - STOCKPILE_UNUSED, stock)?;
    // 8-10: no groups; statistics named as in the campaigns with no rows; two counters.
    writer.word(0)?;
    writer.string(b"Human")?;
    writer.words(2 + 2, 0)?;
    // 11: at war with every other player but the world, each slot a custom chat recipient
    // (`+0xb2c`, 1 from `EEPlayer::InitializeState` 00557182, as the editor saves it).
    for other in 0..PLAYERS {
        writer.word(u32::from(other != player && other != 0 && player != 0))?;
        writer.put(&[1])?;
    }
    blank_player_tail(writer)?;
    assert!(writer.at - before <= PLAYER_BYTES, "within the budget");
    assert!(writer.at - before > 4 * crate::players::UNIT_BUCKETS, "the buckets at least");
    Ok(())
}

/// Steps 12 to 26 of a blank `EEPlayer::Save`: every list empty, every word zero.
fn blank_player_tail(writer: &mut Writer<'_>) -> Result<(), Error> {
    let before = writer.at;
    // 12-14: no air traffic; the selected group (a word, no ids, a word); four flags and words.
    writer.words(1 + 3 + 2, 0)?;
    writer.put(&[0])?;
    writer.word(0)?;
    // 15: the civilization: no powers, two words, two flags, no name.
    writer.civilization(&[], (0, 0), [0, 0], b"")?;
    // 16-17: twenty saved groups, each a word and no ids; the civilization's name again.
    writer.words(2 * 20, 0)?;
    writer.string(b"")?;
    // 18-26: improvements, a list, objects, an empty table, a word, events, two floats and four
    // flags, then two lists.
    writer.words(12, 0)?;
    assert_eq!(writer.at - before, 4 * 6 + 1 + 4 + 12 + 2 + 5 + 160 + 5 + 48, "the tail");
    assert!(writer.at > before, "something written");
    Ok(())
}

/// The name of player `player` ([`players_chunk`]).
fn player_name(player: u32) -> &'static [u8] {
    assert!(player < PLAYERS, "a slot of the diplomacy table");
    match player {
        0 => b"World",
        1 => b"Human",
        _ => b"Computer",
    }
}

/// Writes a scenario header (`EEPSaveGameHeader::Save`) for a new scenario named `name`, with
/// the given chunk kinds listed. The values the campaign files agree on are kept (format
/// 0/231, sixteen player slots of four with an empty name and the last flag set, ten option
/// words with the variant 0 and 3 wonders); victory is allowed, the texts are empty, and the
/// date, the closing word and the players' civilizations are left zero or empty
/// **[gap: their meanings are not read]**. Returns the bytes written.
pub fn header(name: &[u8], kinds: &[ChunkKind], out: &mut [u8]) -> Result<u32, Error> {
    if name.len() > 255 || name.contains(&0) || kinds.len() > crate::CHUNK_COUNT_MAX as usize {
        return Err(Error::Malformed);
    }
    let mut writer = Writer { bytes: out, at: 0 };
    writer.string(name)?;
    writer.string(b"No game description provided.")?;
    writer.word(0)?;
    writer.word(MINOR)?;
    writer.string(b"")?;
    writer.string(b"")?;
    writer.word(0)?;
    for _ in 0..crate::PLAYER_SLOTS {
        writer.word(4)?;
        writer.string(b"")?;
        writer.words(5, 0)?;
        writer.put(&[0, 0, 1])?;
    }
    for word in [1, 1, 0, 1, 0, 13, 0, 0, 3, 0] {
        writer.word(word)?;
    }
    writer.put(&[1, 1, 0, 0, 0, 0, 0, 0])?;
    writer.string(b"")?;
    writer.string(b"")?;
    writer.word(0)?;
    writer.put(&[1])?;
    writer.string(b"")?;
    writer.word(14)?;
    writer.word(u32::try_from(kinds.len()).expect("checked"))?;
    for kind in kinds {
        writer.word(u32::from_le_bytes(kind.code().to_le_bytes()))?;
    }
    for _ in 0..7 {
        writer.string(b"")?;
    }
    writer.word(0)?;
    assert!(writer.at <= HEADER_BYTES_MAX, "a short header");
    assert!(writer.at >= 4 * u32::try_from(kinds.len()).expect("checked"), "the kinds listed");
    assert!(writer.at > 16 * 32, "the player slots at least");
    Ok(writer.at)
}

/// The scratch bytes [`scenario`] needs for a map with these sides.
pub fn scratch_bytes(side_a: u32, side_b: u32) -> Result<u32, Error> {
    let bytes = HEADER_BYTES_MAX + map_bytes(side_a, side_b)? + players_bytes();
    assert!(bytes > HEADER_BYTES_MAX, "the chunks too");
    assert!(bytes > players_bytes(), "the map too");
    Ok(bytes)
}

/// Writes a whole new scenario named `name` into `out`: the [`header`], a flat [`map_chunk`]
/// and a blank [`players_chunk`] with two players in use, each chunk packed
/// ([`crate::write_packed`]), the chunks built in `scratch` ([`scratch_bytes`]). Returns the
/// bytes written.
pub fn scenario(
    name: &[u8],
    map: ((u32, u32), u8, u32),
    shade: &dyn Fn(u32, u32) -> u8,
    scratch: &mut [u8],
    out: &mut [u8],
) -> Result<u32, Error> {
    coloured_scenario((name, &[]), map, shade, scratch, out)
}

/// [`scenario`] with the players' colours beside the name ([`players_chunk`]).
pub fn coloured_scenario(
    (name, colours): (&[u8], &[[f32; 3]]),
    (sides, terrain, seed): ((u32, u32), u8, u32),
    shade: &dyn Fn(u32, u32) -> u8,
    scratch: &mut [u8],
    out: &mut [u8],
) -> Result<u32, Error> {
    let needed = scratch_bytes(sides.0, sides.1)?;
    let scratch = scratch.get_mut(..index(needed)).ok_or(Error::OutputSmall)?;
    let (header_bytes, rest) = scratch.split_at_mut(index(HEADER_BYTES_MAX));
    let (map_bytes_out, players_out) = rest.split_at_mut(index(map_bytes(sides.0, sides.1)?));
    let kinds = [ChunkKind::Map, ChunkKind::Players];
    let header_length = header(name, &kinds, header_bytes)?;
    let map_length = map_chunk(sides, terrain, seed, shade, map_bytes_out)?;
    let players_length = players_chunk(2, colours, players_out)?;
    let chunk = |kind, body| crate::Chunk { major: 0, minor: MINOR, kind, body };
    let chunks = [
        chunk(ChunkKind::Map, &map_bytes_out[..index(map_length)]),
        chunk(ChunkKind::Players, &players_out[..index(players_length)]),
    ];
    assert!(header_length + map_length + players_length <= needed, "inside the scratch");
    let length = crate::write_packed(&header_bytes[..index(header_length)], &chunks, out)?;
    let parsed = crate::Scenario::parse(&out[..index(length)])?;
    assert_eq!(parsed.header.name, name, "the name reads back");
    assert_eq!(parsed.header.chunk_count, 2, "two chunks listed");
    Ok(length)
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;
    use std::vec;

    /// A civilization is written as `EECivilization::Save` (00521df2) writes it: two codes
    /// widened to words after their count, the two counters, the flags and the name.
    #[test]
    fn a_civilization_is_written_as_the_original_saves_it() {
        let mut bytes = [0u8; 64];
        let mut writer = Writer { bytes: &mut bytes, at: 0 };
        writer.civilization(&[0x41, 0x7c2], (5, 9), [1, 0], b"Ra").unwrap();
        let length = index(writer.at);
        let expected: &[u8] =
            &[2, 0, 0, 0, 0x41, 0, 0, 0, 0xc2, 7, 0, 0, 5, 0, 0, 0, 9, 0, 0, 0, 1, 0, 3, 0, 0, 0];
        assert_eq!(&bytes[..length - 3], expected);
        assert_eq!(&bytes[length - 3..length], b"Ra\0");
    }

    /// A new 12 by 20 scenario of terrain 3 reads back: the header, a map of those sides with
    /// every tile terrain 3 and every vertex at 0 with its shade, and 17 players who own
    /// nothing; too small a buffer and a one-player game are refused.
    #[test]
    fn a_new_scenario_reads_back() {
        let sides = (12, 20);
        let mut scratch = vec![0u8; scratch_bytes(12, 20).unwrap() as usize];
        let mut out = vec![0u8; scratch.len() * 2];
        let shade = |x: u32, y: u32| u8::try_from((x + y) % 7).unwrap();
        let length = scenario(b"Blank", (sides, 3, 9), &shade, &mut scratch, &mut out).unwrap();
        let parsed = crate::Scenario::parse(&out[..length as usize]).unwrap();
        assert_eq!((parsed.header.major, parsed.header.minor), (0, MINOR));
        let mut bodies = vec::Vec::new();
        for chunk in parsed.chunks() {
            let chunk = chunk.unwrap();
            let mut body = vec![0u8; chunk.unpacked_bytes() as usize];
            chunk.read_into(&mut body).unwrap();
            bodies.push((chunk.kind, body));
        }
        assert_eq!(bodies.len(), 2);
        let map = map::Map::parse(&bodies[0].1).unwrap();
        assert_eq!((map.side_a, map.side_b, map.default_terrain), (12, 20, 3));
        let tiles = map::cell_counts(12, 20).unwrap().0;
        assert_eq!(map.terrain(&mut |t| assert_eq!((t.terrain, t.variant), (3, 0))), tiles);
        map.vertices(&mut |v| assert_eq!((v.height, v.shade), (0.0, shade(v.x, v.y))));
        let mut names = vec::Vec::new();
        let mut recipients = vec::Vec::new();
        let mut each = |p: crate::players::Player<'_>| {
            names.push(p.name.to_vec());
            recipients.push(p.chat_custom);
        };
        crate::players::read(&bodies[1].1, &mut each, &mut |_| {}).unwrap();
        assert!(recipients.iter().all(|r| *r == 0x1_ffff), "every slot a recipient, as saved");
        assert_eq!(names.len(), 17);
        assert_eq!((&names[0][..], &names[16][..]), (&b"World"[..], &b"Computer"[..]));
        assert_eq!(names[1], b"Human", "the person's");
        assert_eq!(players_chunk(1, &[], &mut out), Err(Error::Malformed));
        let mut small = vec![0u8; 64];
        assert!(scenario(b"Blank", (sides, 3, 9), &shade, &mut scratch, &mut small).is_err());
    }

    /// The players' colours go to player 1 on; the world and a player past them are grey.
    #[test]
    fn the_colours_go_to_the_players_from_the_first() {
        let colours = [[1.0, 0.0, 0.0], [0.0, 0.25, 1.0]];
        let mut out = vec![0u8; players_bytes() as usize];
        let length = players_chunk(2, &colours, &mut out).unwrap() as usize;
        let mut found = vec::Vec::new();
        crate::players::read(&out[..length], &mut |p| found.push(p.color), &mut |_| {}).unwrap();
        assert_eq!(found[..4], [GREY, colours[0], colours[1], GREY]);
        assert_eq!(found.len(), PLAYERS as usize, "every player");
    }

    /// A file of three players gets the other fourteen, each in the first colour free with the
    /// full stock of each resource; the players it had and the number in use stay, and a full
    /// chunk is left alone.
    #[test]
    fn the_empty_slots_are_filled() {
        let colours: vec::Vec<[f32; 3]> = (0..17u8).map(|c| [f32::from(c), 0.0, 1.0]).collect();
        let mut full = vec![0u8; players_bytes() as usize];
        let length = players_chunk(3, &[colours[0], colours[2]], &mut full).unwrap() as usize;
        full.truncate(length);
        let mut room = vec![0u8; filled_bytes(&full).unwrap() as usize];
        assert_eq!(fill_players(&full, &colours, &mut room), Ok(None), "no slot empty");
        // The file's first three players alone.
        let mut short = vec![0u8; 12];
        short[..4].copy_from_slice(&3u32.to_le_bytes());
        short[4..8].copy_from_slice(&3u32.to_le_bytes());
        short[8..].copy_from_slice(&1u32.to_le_bytes());
        let mut records = vec![0u8; players_bytes() as usize];
        let mut writer = Writer { bytes: &mut records, at: 0 };
        for (player, colour) in (0..).zip([GREY, colours[0], colours[2]]) {
            blank_player(&mut writer, player, colour, 0).unwrap();
        }
        let length = writer.at as usize;
        short.extend_from_slice(&records[..length]);
        let written = fill_players(&short, &colours, &mut room).unwrap().unwrap() as usize;
        let mut found = vec::Vec::new();
        let mut stocks = vec::Vec::new();
        let mut read = |p: crate::players::Player<'_>| {
            found.push((p.color, p.stockpile[2]));
            stocks.push(p.stockpile);
        };
        let summary = crate::players::read(&room[..written], &mut read, &mut |_| {}).unwrap();
        assert_eq!((summary.players, summary.players_in_use), (PLAYERS, 3));
        assert_eq!(found[..3], [(GREY, 0), (colours[0], 0), (colours[2], 0)], "as they were");
        assert_eq!(found[3..5], [(colours[1], 999_999), (colours[3], 999_999)], "the free ones");
        assert_eq!(found[16], (colours[15], 999_999), "the last");
        // `SetResourceStockpiles_0055b8bb` sets the five resources, not slots 0 and 1.
        let filled = [0, 0, 999_999, 999_999, 999_999, 999_999, 999_999];
        assert!(stocks[3..].iter().all(|stock| *stock == filled), "the resources alone");
    }
}
