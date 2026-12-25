//! The world chunk (kind 7, `EEPWorldHelper::Restore` 0053fd52): the game's settings as a
//! scenario or saved game keeps them (`notes/saved-games-format.md` 2).
//!
//! ```text
//! u32 teams, each: u32 n, n x u32 player numbers
//!                  (before 0.0xe1 also u32 m, m x u32, which the loader drops)
//! u32 wonders needed, f32 time of day, u8 flag, f32 zoom, u32 population limit, f32 game speed,
//! u8 victory allowed, u8, u8, u8, u32 town counter, u16 herd counter
//! u32 entries, each: u32, string, 3 x f32 colour, string, u32       (FUN_005c2c10)
//! u8, u8 (only from version 0.0xd2 on, never for major 1)          (FUN_0064f69a)
//! ```

use crate::{Cursor, Error, index, writer::Writer};

/// The most teams a chunk may list; campaign chunks list 7 to 14.
pub const TEAM_COUNT_MAX: u32 = 256;
/// The most members a team may list: every player slot, the world's included.
pub const MEMBER_COUNT_MAX: u32 = crate::players::PLAYER_COUNT_MAX;
/// The most entries `FUN_005c2c10` may restore; every campaign chunk has none.
pub const ENTRY_COUNT_MAX: u32 = 1024;
/// The most words an older team's dropped list may hold.
pub const DROPPED_COUNT_MAX: u32 = 1 << 16;

/// Whether each team of format `(major, minor)` is followed by the list its sub-object drops:
/// `EETeam::Restore` (0052bda2) hands the stream to the object at its `+0x14` (vtable
/// 0082c8d8, slot 2 at 0052c559), which reads a count and that many words into a list it frees
/// at once, only for major 0 below minor 0xe1. `EETeam::Save` (0052be02) writes no such list.
pub fn team_lists((major, minor): (u32, u32)) -> bool {
    let lists = major == 0 && minor < 0xe1;
    assert!(!lists || minor < 0xe1, "only older formats");
    assert!(lists || major != 0 || minor >= 0xe1, "every older format");
    lists
}

/// The settings a world chunk holds. Names follow the `EEPWorldHelper_The_...` strings, which
/// the binary keeps in the order the fields are restored **[likely]**; where the field lands in
/// the world is in the note.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings<'a> {
    /// The teams, as [`Settings::team`] reads them.
    teams: &'a [u8],
    pub team_count: u32,
    /// Whether each team is followed by its dropped list ([`team_lists`]).
    pub team_lists: bool,
    /// Wonders needed for a wonder victory (the world's `+0xb88`) **[sure]**.
    pub wonders_needed: u32,
    /// The world's `+0xb74` ("Time of Day").
    pub time_of_day: f32,
    /// The helper's `+0x36` ("Water Level" by position); the saving constructor always writes 0.
    pub water_flag: bool,
    /// The global `DAT_00918db0` ("Zoom").
    pub zoom: f32,
    /// The game's population limit for all players together (the world's `+0xd0`) **[sure]**.
    pub population_limit: u32,
    /// The game speed (the world's `+0xc0`, `DAT_009183c0`) **[sure]**.
    pub game_speed: f32,
    /// Whether victory is allowed (the world's `+0xb96`) **[sure]**.
    pub victory_allowed: bool,
    /// The world's `+0xb9b` ("Unit Improvements").
    pub unit_improvements: u8,
    /// The world's `+0xb9f` ("Teams Locked" by position; see the note).
    pub teams_locked: u8,
    /// The world's `+0xb9a` ("Cheat Codes Allowed").
    pub cheats_allowed: u8,
    /// The next town and herd ids (the world's `+0xb6c` and `+0xb68`).
    pub town_counter: u32,
    pub herd_counter: u16,
    /// What `FUN_005c2c10` restores **[gap: their meaning]**, as [`Settings::entries`] reads
    /// them.
    pub entry_count: u32,
    entries: &'a [u8],
    /// The two bytes `FUN_0064f69a` restores into the main game form (`+0x5e2`, `+0x5e3`);
    /// zero when the version predates them.
    pub interface: [u8; 2],
}

impl Settings<'_> {
    /// Team `team`'s members, by player number, handed to `member` in file order. Returns the
    /// count, or `None` past the last team.
    pub fn team(&self, team: u32, member: &mut dyn FnMut(u32)) -> Option<u32> {
        if team >= self.team_count {
            return None;
        }
        assert!(team < self.team_count, "a team the chunk lists");
        let mut cursor = Cursor { bytes: self.teams, offset: 0 };
        for _ in 0..team {
            let count = cursor.u32().expect("framed when read");
            cursor.take(4 * count).expect("framed when read");
            self.skip_dropped(&mut cursor);
        }
        let count = cursor.u32().expect("framed when read");
        for _ in 0..count {
            member(cursor.u32().expect("framed when read"));
        }
        assert!(count <= MEMBER_COUNT_MAX, "bounded when read");
        assert!(index(cursor.offset) <= self.teams.len(), "inside the teams");
        Some(count)
    }
}

impl<'a> Settings<'a> {
    /// Team `team`'s dropped list ([`team_lists`]), as its count and words; empty for a format
    /// without them.
    pub fn dropped(&self, team: u32) -> (u32, &'a [u8]) {
        assert!(team < self.team_count, "a team the chunk lists");
        if !self.team_lists {
            return (0, &[]);
        }
        let mut cursor = Cursor { bytes: self.teams, offset: 0 };
        for _ in 0..team {
            let count = cursor.u32().expect("framed when read");
            cursor.take(4 * count).expect("framed when read");
            self.skip_dropped(&mut cursor);
        }
        let count = cursor.u32().expect("framed when read");
        cursor.take(4 * count).expect("framed when read");
        let dropped = cursor.u32().expect("framed when read");
        assert!(dropped <= DROPPED_COUNT_MAX, "bounded when read");
        let words = cursor.take(4 * dropped).expect("framed when read");
        assert_eq!(words.len(), index(4 * dropped), "a word each");
        (dropped, words)
    }

    fn skip_dropped(&self, cursor: &mut Cursor<'_>) {
        if self.team_lists {
            let count = cursor.u32().expect("framed when read");
            assert!(count <= DROPPED_COUNT_MAX, "bounded when read");
            cursor.take(4 * count).expect("framed when read");
        }
        assert!(index(cursor.offset) <= self.teams.len(), "inside the teams");
    }
}

/// One entry `FUN_005c2c10` restores: a word, a string, a colour, a string and a word
/// (the chat log's lines: the kind, the speaker, its colour, the words and how long it showed).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Entry<'a> {
    pub first: u32,
    pub label: &'a [u8],
    pub colour: [f32; 3],
    pub text: &'a [u8],
    pub last: u32,
}

impl<'a> Settings<'a> {
    /// The entries, in file order.
    pub fn entries(&self) -> impl Iterator<Item = Entry<'a>> + 'a {
        // The bytes begin with the count, which `read` framed.
        let mut cursor = Cursor { bytes: self.entries, offset: 0 };
        let count = if self.entries.is_empty() { 0 } else { cursor.u32().expect("framed") };
        assert_eq!(count, self.entry_count, "the count read");
        (0..count).map(move |_| {
            let first = cursor.u32().expect("framed when read");
            let label = cursor.string().expect("framed when read");
            let colour = [cursor.f32(), cursor.f32(), cursor.f32()].map(|v| v.expect("framed"));
            let text = cursor.string().expect("framed when read");
            Entry { first, label, colour, text, last: cursor.u32().expect("framed when read") }
        })
    }
}

/// Writes a world chunk as `EEPWorldHelper::Save` (0053feb8) does, for format `(major,
/// minor)`: the teams (`SaveTeams_0053ffe5`, each by `EETeam::Save` 0052be02: a count and the
/// player numbers), the twelve settings with the widths [`read`] reads, the entries
/// (`SaveColoredStringEntries_005c2ce9`) and the main form's two bytes
/// (`SaveMainFormFlags_0064f6e0`). The original's saver always writes its own format, which
/// holds the two bytes; for an older format they are left out, as its loader would not read
/// them. Returns the bytes written.
pub fn write(
    settings: &Settings<'_>,
    (major, minor): (u32, u32),
    out: &mut [u8],
) -> Result<u32, Error> {
    let mut writer = Writer::new(out);
    writer.u32(settings.team_count)?;
    for team in 0..settings.team_count {
        let mut members = [0u32; MEMBER_COUNT_MAX as usize];
        let mut count = 0usize;
        settings.team(team, &mut |member| {
            members[count] = member;
            count += 1;
        });
        writer.u32(u32::try_from(count).expect("bounded when read"))?;
        for member in &members[..count] {
            writer.u32(*member)?;
        }
        // An older format's list as read; for a format without one in the file, an empty one.
        if team_lists((major, minor)) {
            let (dropped, words) = settings.dropped(team);
            writer.u32(dropped)?;
            writer.put(words)?;
        }
    }
    writer.u32(settings.wonders_needed)?;
    writer.f32(settings.time_of_day)?;
    writer.u8(u8::from(settings.water_flag))?;
    writer.f32(settings.zoom)?;
    writer.u32(settings.population_limit)?;
    writer.f32(settings.game_speed)?;
    writer.put(&[u8::from(settings.victory_allowed), settings.unit_improvements])?;
    writer.put(&[settings.teams_locked, settings.cheats_allowed])?;
    writer.u32(settings.town_counter)?;
    writer.u16(settings.herd_counter)?;
    writer.u32(settings.entry_count)?;
    for entry in settings.entries() {
        writer.u32(entry.first)?;
        writer.string(entry.label)?;
        for value in entry.colour {
            writer.f32(value)?;
        }
        writer.string(entry.text)?;
        writer.u32(entry.last)?;
    }
    if major > 1 || major == 0 && minor > 0xd1 {
        writer.put(&settings.interface)?;
    }
    assert!(writer.at >= 4 + 4 * settings.team_count + 4 * 6 + 5 + 2, "every field");
    assert!(index(writer.at) <= writer.bytes.len(), "inside the buffer");
    Ok(writer.at)
}

/// What a game holds of the world chunk beside [`Played`], for [`write_parts`]: the teams, the
/// camera's zoom (`DAT_00918db0`), the chat log's lines and the main form's two bytes.
#[allow(missing_debug_implementations, reason = "it holds closures")]
pub struct Parts<'a> {
    /// The number of teams, and each team's members by player number into the buffer given,
    /// returning how many.
    pub team_count: u32,
    pub team: &'a dyn Fn(u32, &mut [u32; MEMBER_COUNT_MAX as usize]) -> u32,
    pub zoom: f32,
    /// The number of lines, and each line by its index, oldest first.
    pub entry_count: u32,
    pub entry: &'a dyn Fn(u32) -> Entry<'a>,
    pub interface: [u8; 2],
}

/// Writes a world chunk of the original's own format (0.231: no dropped team lists, the main
/// form's bytes) from what a game holds, as `EEPWorldHelper::Save` (0053feb8) writes it from the
/// saving constructor's copy of the world (0053fc80): the teams, the wonders, the time of day,
/// the water byte the constructor always writes 0, the zoom, the limit, the speed, victory, the
/// three flags and the two counters, the chat log's lines and the main form's bytes. Returns the
/// bytes written.
pub fn write_parts(played: &Played, parts: &Parts<'_>, out: &mut [u8]) -> Result<u32, Error> {
    if parts.team_count > TEAM_COUNT_MAX || parts.entry_count > ENTRY_COUNT_MAX {
        return Err(Error::Malformed);
    }
    let mut writer = Writer::new(out);
    writer.u32(parts.team_count)?;
    for team in 0..parts.team_count {
        let mut members = [0u32; MEMBER_COUNT_MAX as usize];
        let count = (parts.team)(team, &mut members);
        assert!(count <= MEMBER_COUNT_MAX, "a member a slot");
        writer.u32(count)?;
        for member in &members[..index(count)] {
            writer.u32(*member)?;
        }
    }
    writer.u32(played.wonders_needed)?;
    writer.f32(played.time_of_day)?;
    writer.u8(0)?;
    writer.f32(parts.zoom)?;
    writer.u32(played.population_limit)?;
    writer.f32(played.game_speed)?;
    writer.put(&[u8::from(played.victory_allowed), played.unit_improvements])?;
    writer.put(&[played.teams_locked, played.cheats_allowed])?;
    writer.u32(played.town_counter)?;
    writer.u16(played.herd_counter)?;
    writer.u32(parts.entry_count)?;
    for line in 0..parts.entry_count {
        let entry = (parts.entry)(line);
        writer.u32(entry.first)?;
        writer.string(entry.label)?;
        for value in entry.colour {
            writer.f32(value)?;
        }
        writer.string(entry.text)?;
        writer.u32(entry.last)?;
    }
    writer.put(&parts.interface)?;
    assert!(writer.at >= 4 + 4 * parts.team_count + 4 * 6 + 5 + 2 + 2, "every field");
    assert!(index(writer.at) <= writer.bytes.len(), "inside the buffer");
    Ok(writer.at)
}

/// Reads a whole unpacked world chunk of version `(major, minor)` (the chunk's own), which must
/// end exactly at its last byte.
pub fn read(chunk: &[u8], (major, minor): (u32, u32)) -> Result<Settings<'_>, Error> {
    let mut cursor = Cursor { bytes: chunk, offset: 0 };
    let team_count = cursor.u32()?;
    if team_count > TEAM_COUNT_MAX {
        return Err(Error::Malformed);
    }
    let teams_at = cursor.offset;
    let lists = team_lists((major, minor));
    for _ in 0..team_count {
        let members = cursor.u32()?;
        if members > MEMBER_COUNT_MAX {
            return Err(Error::Malformed);
        }
        cursor.take(4 * members)?;
        if lists {
            let dropped = cursor.u32()?;
            if dropped > DROPPED_COUNT_MAX {
                return Err(Error::Malformed);
            }
            cursor.take(4 * dropped)?;
        }
    }
    let teams = &chunk[index(teams_at)..index(cursor.offset)];
    let mut settings = scalars(&mut cursor, teams, team_count)?;
    settings.team_lists = lists;
    let entries_at = cursor.offset;
    settings.entry_count = entries(&mut cursor)?;
    settings.entries = &chunk[index(entries_at)..index(cursor.offset)];
    // `FUN_0064f69a` reads its two bytes for a major above 1, or major 0 from minor 0xd2.
    if major > 1 || major == 0 && minor > 0xd1 {
        settings.interface = [cursor.u8()?, cursor.u8()?];
    }
    if !cursor.at_end() {
        return Err(Error::Malformed);
    }
    assert!(settings.team_count <= TEAM_COUNT_MAX);
    assert!(settings.entry_count <= ENTRY_COUNT_MAX);
    assert!(teams.len() >= index(4 * team_count), "a count word a team at least");
    assert!(
        settings.interface == [0; 2] || major > 1 || major == 0 && minor > 0xd1,
        "the interface bytes only where the version has them"
    );
    Ok(settings)
}

/// The settings play changes, as [`set_settings`] writes them: what `EEPWorldHelper`'s saving
/// constructor (0053fc80) takes from the world, but the zoom (`DAT_00918db0`, the camera's,
/// which the file keeps); the water byte it always writes 0.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Played {
    pub population_limit: u32,
    pub wonders_needed: u32,
    pub victory_allowed: bool,
    /// The time of day (`+0x1c`, from the world's `+0xb74`) and the game speed (`+0x24`, from
    /// `+0xc0`).
    pub time_of_day: f32,
    pub game_speed: f32,
    /// The last herd id given (`+0x34`, from the world's `+0xb68`).
    pub herd_counter: u16,
    /// The world's `+0xb9b`, `+0xb9f` and `+0xb9a` (helper `+0x38`, `+0x39`, `+0x3a`), and the
    /// last town id given (`+0x30`, from `+0xb6c`).
    pub unit_improvements: u8,
    pub teams_locked: u8,
    pub cheats_allowed: u8,
    pub town_counter: u32,
}

/// Writes the played settings into an unpacked world chunk of version `version`, in place, where
/// `EEPWorldHelper::Save` (0053feb8) writes them: after the teams, the wonders word, the time of
/// day, the water byte (0), the zoom (left as it is), the limit, the speed, the victory byte,
/// the three flags, the town counter and the herd counter. Refused unless the chunk reads.
pub fn set_settings(chunk: &mut [u8], version: (u32, u32), played: Played) -> Result<(), Error> {
    let teams_bytes = u32::try_from(read(chunk, version)?.teams.len()).expect("inside a chunk");
    let start = 4 + teams_bytes;
    crate::players::put_word(chunk, start, played.wonders_needed);
    crate::players::put_word(chunk, start + 4, played.time_of_day.to_bits());
    crate::players::put_word(chunk, start + 4 + 4 + 1 + 4, played.population_limit);
    crate::players::put_word(chunk, start + 4 + 4 + 1 + 4 + 4, played.game_speed.to_bits());
    // The helper's `+0x36` is written 0 whatever the world holds.
    chunk[index(start + 4 + 4)] = 0;
    let victory_at = index(start + 4 + 4 + 1 + 4 + 4 + 4);
    chunk[victory_at] = u8::from(played.victory_allowed);
    chunk[victory_at + 1] = played.unit_improvements;
    chunk[victory_at + 2] = played.teams_locked;
    chunk[victory_at + 3] = played.cheats_allowed;
    let town_at = victory_at + 4;
    chunk[town_at..town_at + 4].copy_from_slice(&played.town_counter.to_le_bytes());
    let herd_at = town_at + 4;
    chunk[herd_at..herd_at + 2].copy_from_slice(&played.herd_counter.to_le_bytes());
    let again = read(chunk, version)?;
    assert_eq!(again.population_limit, played.population_limit, "the limit reads back");
    assert_eq!(again.wonders_needed, played.wonders_needed, "the wonders read back");
    assert_eq!(again.victory_allowed, played.victory_allowed, "victory reads back");
    assert_eq!(again.time_of_day.to_bits(), played.time_of_day.to_bits(), "the sun reads back");
    assert_eq!(again.game_speed.to_bits(), played.game_speed.to_bits(), "the speed reads back");
    assert_eq!(again.herd_counter, played.herd_counter, "the herd counter reads back");
    assert_eq!(again.town_counter, played.town_counter, "the town counter reads back");
    assert!(!again.water_flag, "the water byte written 0");
    let flags = (again.unit_improvements, again.teams_locked, again.cheats_allowed);
    assert_eq!(flags, (played.unit_improvements, played.teams_locked, played.cheats_allowed));
    Ok(())
}

/// The settings after the teams, in the order `EEPWorldHelper::Restore` reads them.
fn scalars<'a>(
    cursor: &mut Cursor<'a>,
    teams: &'a [u8],
    team_count: u32,
) -> Result<Settings<'a>, Error> {
    let before = cursor.offset;
    let wonders_needed = cursor.u32()?;
    let time_of_day = cursor.f32()?;
    let water_flag = cursor.u8()? != 0;
    let zoom = cursor.f32()?;
    let population_limit = cursor.u32()?;
    let game_speed = cursor.f32()?;
    let victory_allowed = cursor.u8()? != 0;
    let (unit_improvements, teams_locked, cheats_allowed) =
        (cursor.u8()?, cursor.u8()?, cursor.u8()?);
    let town_counter = cursor.u32()?;
    let herd = cursor.take(2)?;
    let herd_counter = u16::from_le_bytes([herd[0], herd[1]]);
    assert_eq!(cursor.offset - before, 4 * 6 + 5 + 2, "six words, five bytes, a half word");
    assert!(index(cursor.offset) <= cursor.bytes.len());
    Ok(Settings {
        teams,
        team_count,
        team_lists: false,
        wonders_needed,
        time_of_day,
        water_flag,
        zoom,
        population_limit,
        game_speed,
        victory_allowed,
        unit_improvements,
        teams_locked,
        cheats_allowed,
        town_counter,
        herd_counter,
        entry_count: 0,
        entries: &[],
        interface: [0; 2],
    })
}

/// `FUN_005c2c10`: a count, then per entry a word, a string, a colour, a string and a word.
fn entries(cursor: &mut Cursor<'_>) -> Result<u32, Error> {
    let count = cursor.u32()?;
    if count > ENTRY_COUNT_MAX {
        return Err(Error::Malformed);
    }
    let before = cursor.offset;
    for _ in 0..count {
        cursor.u32()?;
        cursor.string()?;
        cursor.take(4 * 3)?;
        cursor.string()?;
        cursor.u32()?;
    }
    assert!(cursor.offset - before >= count * (4 * 7), "each entry has its fixed parts");
    assert!(count <= ENTRY_COUNT_MAX);
    Ok(count)
}

/// takes a loaded scenario's speed from here (`EEWorld::SetUpGame_0052e7c8`), so it sets the
/// length of every physics tick, `1000 · speed / rate` ms. Refused unless the chunk reads.
pub fn set_game_speed(chunk: &mut [u8], version: (u32, u32), speed: f32) -> Result<(), Error> {
    assert!(speed.is_finite() && speed > 0.0, "a positive speed");
    let teams_bytes = u32::try_from(read(chunk, version)?.teams.len()).expect("inside a chunk");
    let at = 4 + teams_bytes + 4 + 4 + 1 + 4 + 4;
    crate::players::put_word(chunk, at, speed.to_bits());
    let again = read(chunk, version)?;
    assert_eq!(again.game_speed.to_bits(), speed.to_bits(), "the speed reads back");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A chunk laid out as `EEPWorldHelper::Save` writes it.
    fn chunk(interface: bool) -> [u8; 80] {
        let mut bytes = [0u8; 80];
        let mut at = 0usize;
        let mut put = |field: &[u8]| {
            bytes[at..at + field.len()].copy_from_slice(field);
            at += field.len();
        };
        put(&2u32.to_le_bytes());
        put(&1u32.to_le_bytes());
        put(&4u32.to_le_bytes());
        put(&2u32.to_le_bytes());
        put(&2u32.to_le_bytes());
        put(&1u32.to_le_bytes());
        put(&3u32.to_le_bytes());
        put(&0.35f32.to_le_bytes());
        put(&[0]);
        put(&1.0f32.to_le_bytes());
        put(&334u32.to_le_bytes());
        put(&1.5f32.to_le_bytes());
        put(&[1, 0, 1, 0]);
        put(&2949u32.to_le_bytes());
        put(&36304u16.to_le_bytes());
        put(&0u32.to_le_bytes());
        if interface {
            put(&[1, 0]);
        }
        bytes
    }

    /// `chunk` without its teams, for formats whose teams carry a dropped list: the bytes and
    /// the length without the interface bytes.
    fn teamless(interface: bool) -> ([u8; 80], usize) {
        let with_teams = chunk(interface);
        let mut bytes = [0u8; 80];
        bytes[4..60].copy_from_slice(&with_teams[24..]);
        (bytes, 4 + 4 * 6 + 5 + 2 + 4)
    }

    /// Every field is read where `EEPWorldHelper::Restore` reads it, the teams in file order,
    /// and the chunk must end at its last byte.
    #[test]
    fn a_world_chunk_reads_field_by_field() {
        let bytes = chunk(true);
        let length = 4 + 8 + 12 + 4 * 6 + 5 + 2 + 4 + 2;
        let settings = read(&bytes[..length], (0, 231)).unwrap();
        assert_eq!(settings.team_count, 2);
        let mut members = [0u32; 4];
        let mut seen = 0;
        assert_eq!(
            settings.team(1, &mut |m| {
                members[seen] = m;
                seen += 1
            }),
            Some(2)
        );
        assert_eq!(members[..2], [2, 1]);
        assert_eq!(settings.team(2, &mut |_| {}), None, "past the last team");
        assert_eq!(settings.wonders_needed, 3);
        assert_eq!(settings.population_limit, 334);
        assert_eq!((settings.game_speed, settings.zoom), (1.5, 1.0));
        assert!(settings.victory_allowed && !settings.water_flag);
        assert_eq!(
            (settings.teams_locked, settings.town_counter, settings.herd_counter),
            (1, 2949, 36304)
        );
        assert_eq!(settings.interface, [1, 0]);
        assert_eq!(read(&bytes[..length - 1], (0, 231)), Err(Error::Truncated));
        assert_eq!(read(&bytes[..length + 1], (0, 231)), Err(Error::Malformed), "trailing");
    }

    /// The played settings are written where the reader finds them (0053fc80's fields), the
    /// water byte as 0 whatever the file had, and the zoom and the rest unchanged; a chunk
    /// that does not read is refused.
    #[test]
    fn played_settings_are_written_in_place() {
        let mut bytes = chunk(true);
        let length = 4 + 8 + 12 + 4 * 6 + 5 + 2 + 4 + 2;
        // The water byte, after the teams, the wonders and the time of day, set to show it is
        // cleared.
        bytes[24 + 8] = 1;
        let before = read(&bytes[..length], (0, 231)).map(|s| (s.zoom, s.interface)).unwrap();
        let played = Played {
            population_limit: 500,
            wonders_needed: 1,
            victory_allowed: false,
            time_of_day: 0.75,
            game_speed: 1.5,
            herd_counter: 0x1234,
            unit_improvements: 0,
            teams_locked: 2,
            cheats_allowed: 3,
            town_counter: 77,
        };
        set_settings(&mut bytes[..length], (0, 231), played).unwrap();
        let after = read(&bytes[..length], (0, 231)).unwrap();
        assert_eq!((after.population_limit, after.wonders_needed), (500, 1));
        assert!(!after.victory_allowed && !after.water_flag);
        assert_eq!((after.time_of_day, after.game_speed, after.herd_counter), (0.75, 1.5, 0x1234));
        let flags = (after.unit_improvements, after.teams_locked, after.cheats_allowed);
        assert_eq!((flags, after.town_counter), ((0, 2, 3), 77));
        assert_eq!((after.zoom, after.interface), before, "the rest kept");
        assert_eq!(set_settings(&mut bytes[..length - 1], (0, 231), played), Err(Error::Truncated));
    }

    /// A chunk read and written again is the same bytes, with and without the interface
    /// bytes, and with an entry; a buffer a byte short is refused.
    #[test]
    fn a_world_chunk_writes_back() {
        let length = 4 + 8 + 12 + 4 * 6 + 5 + 2 + 4 + 2;
        let bytes = chunk(true);
        let mut out = [0u8; 128];
        let settings = read(&bytes[..length], (0, 231)).unwrap();
        assert_eq!(write(&settings, (0, 231), &mut out), Ok(u32::try_from(length).unwrap()));
        assert_eq!(out[..length], bytes[..length]);
        assert_eq!(write(&settings, (0, 231), &mut out[..length - 1]), Err(Error::OutputSmall));
        let (older, older_length) = teamless(false);
        let settings = read(&older[..older_length], (0, 0xd1)).unwrap();
        let written = write(&settings, (0, 0xd1), &mut out);
        assert_eq!(written, Ok(u32::try_from(older_length).unwrap()));
        assert_eq!(out[..older_length], older[..older_length]);
        let mut with_entry = [0u8; 128];
        let before_entries = older_length - 4;
        with_entry[..before_entries].copy_from_slice(&older[..before_entries]);
        // The count, then one entry: a word, an empty label, a colour, "x" and a word.
        let entry: [&[u8]; 7] = [
            &[1, 0, 0, 0],
            &[9, 0, 0, 0],
            &[1, 0, 0, 0, 0],
            &[0; 12],
            &[2, 0, 0, 0, b'x', 0],
            &[5, 0, 0, 0],
            &[],
        ];
        let mut at = before_entries;
        for field in entry {
            with_entry[at..at + field.len()].copy_from_slice(field);
            at += field.len();
        }
        let settings = read(&with_entry[..at], (0, 0xd1)).unwrap();
        let read_entry = settings.entries().next().unwrap();
        assert_eq!((read_entry.label, read_entry.text, read_entry.last), (&b""[..], &b"x"[..], 5));
        assert_eq!(write(&settings, (0, 0xd1), &mut out), Ok(u32::try_from(at).unwrap()));
        assert_eq!(out[..at], with_entry[..at]);
    }

    /// Before 0.0xe1 each team is followed by the list `EETeam::Restore`'s sub-object reads and
    /// drops: the members are still the team's, the list writes back for that format, and the
    /// current format writes none.
    #[test]
    fn older_teams_carry_a_dropped_list() {
        let mut bytes = [0u8; 96];
        // One team of player 3, then a dropped list of two words, then the scalars of `chunk`.
        let team = [1u32, 1, 3, 2, 7, 8];
        for (at, word) in team.iter().enumerate() {
            bytes[4 * at..4 * at + 4].copy_from_slice(&word.to_le_bytes());
        }
        let current = chunk(true);
        let scalars = 4 + 8 + 12;
        let tail = 4 * 6 + 5 + 2 + 4 + 2;
        bytes[24..24 + tail].copy_from_slice(&current[scalars..scalars + tail]);
        let length = 24 + tail;
        let settings = read(&bytes[..length], (0, 0xe0)).unwrap();
        let mut members = [0u32; 2];
        let mut seen = 0usize;
        settings.team(0, &mut |member| {
            members[seen] = member;
            seen += 1;
        });
        assert_eq!((seen, members[0]), (1, 3));
        assert_eq!(settings.dropped(0).0, 2);
        assert_eq!(settings.population_limit, 334, "the scalars after the list");
        let mut out = [0u8; 128];
        assert_eq!(write(&settings, (0, 0xe0), &mut out), Ok(u32::try_from(length).unwrap()));
        assert_eq!(out[..length], bytes[..length]);
        assert_eq!(write(&settings, (0, 0xe1), &mut out), Ok(u32::try_from(length - 12).unwrap()));
        assert!(read(&bytes[..length], (0, 0xe1)).is_err(), "no list from 0.0xe1");
    }

    /// Before version 0.0xd2, and for major 1, the two interface bytes are not there.
    #[test]
    fn older_chunks_have_no_interface_bytes() {
        let (bytes, length) = teamless(false);
        let settings = read(&bytes[..length], (0, 0xd1)).unwrap();
        assert_eq!(settings.interface, [0, 0]);
        assert!(read(&bytes[..length], (1, 0)).is_ok(), "major 1 skips them too");
        assert_eq!(read(&bytes[..length], (0, 0xd2)), Err(Error::Truncated));
    }

    /// A team longer than every player slot, or more teams than the bound, is refused before
    /// anything is read for it.
    #[test]
    fn oversized_counts_are_refused() {
        let mut bytes = chunk(true);
        bytes[4..8].copy_from_slice(&(MEMBER_COUNT_MAX + 1).to_le_bytes());
        assert_eq!(read(&bytes, (0, 231)), Err(Error::Malformed));
        bytes[..4].copy_from_slice(&(TEAM_COUNT_MAX + 1).to_le_bytes());
        assert_eq!(read(&bytes, (0, 231)), Err(Error::Malformed));
    }
}
