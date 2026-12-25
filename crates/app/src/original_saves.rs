//! A running game written as the original's saved game (`notes/saved-games-format.md` 6): the
//! file the game started from (a scenario or a saved game) with its players chunk
//! (`game::original::save_players`), its world chunk's settings (`save_settings`), its
//! multiplayer chunk's clock and generator (`save_clock`) and its checksum chunk's word
//! (`World::write_saved_checksum`), its calamities (`World::save_calamities`) and its
//! environment (`game::environment::Environment::saved_over`) written from the world, its scenario
//! chunk from the triggers (`crate::original_triggers`), the other
//! chunks as they were (`scenario::replace_chunks`), as the savers lay them out
//! (`SaveGame_00540da3`'s chunks). What the port does not model stays as the file had it.

use game::world::World;

/// Room for the calamities in play (`game::calamity::CALAMITIES_MAX` of them, each with a
/// contagion of at most `INFECTED_MAX` units).
const CALAMITIES_BYTES_MAX: usize =
    8 + game::calamity::CALAMITIES_MAX * (160 + 4 * game::calamity::INFECTED_MAX);

/// The chunk `kind` of `file`, unpacked, with its version.
pub(crate) fn unpacked(
    file: &[u8],
    kind: scenario::ChunkKind,
) -> Result<(Vec<u8>, (u32, u32)), String> {
    let parsed = scenario::Scenario::parse(file).map_err(|e| format!("saved game: {e:?}"))?;
    let chunk = parsed.chunks().flatten().find(|c| c.kind == kind);
    let chunk = chunk.ok_or_else(|| format!("no {kind:?} chunk"))?;
    let mut body = vec![0u8; chunk.unpacked_bytes() as usize];
    chunk.read_into(&mut body).map_err(|e| format!("{kind:?}: {e:?}"))?;
    assert_eq!(body.len(), chunk.unpacked_bytes() as usize, "the whole chunk");
    Ok((body, (chunk.major, chunk.minor)))
}

/// Puts the chat log's lines a saved game in the original's format keeps (its world chunk's
/// entries, `LoadColoredStringEntries_005c2c10`) in `said`; a file with none, or that does not
/// read, leaves it as it is.
pub fn restore_said(path: &std::path::Path, said: &mut crate::chat_history::History) {
    let Ok(file) = std::fs::read(path) else { return };
    let Ok((body, version)) = unpacked(&file, scenario::ChunkKind::World) else { return };
    let Ok(settings) = scenario::world::read(&body, version) else { return };
    said.restore(&settings);
    assert!(said.len() <= crate::chat_history::ENTRIES_MAX, "a bounded history");
    assert!(settings.entry_count > 0 || said.is_empty(), "the file's lines alone");
}

/// Whether the saved game's briefing button blinks (the first byte `LoadMainFormFlags_0064f69a`
/// reads into the main game form, `+0x5e2`, which the form's opening hands to `FUN_005d6cfe`).
pub fn briefing_blinks(path: &std::path::Path) -> bool {
    let Ok(file) = std::fs::read(path) else { return false };
    let Ok((body, version)) = unpacked(&file, scenario::ChunkKind::World) else { return false };
    let blinks = scenario::world::read(&body, version).is_ok_and(|s| s.interface[0] != 0);
    assert!(!blinks || body.len() >= 2, "the bytes were read");
    blinks
}

/// The checksum chunk for `world` saved over `file` with the players chunk `players`
/// (`FUN_0054020b`, `notes/players.md` 16): the word over the players the chunk holds, with
/// their names, and the map seed the file keeps as its generic chunk. None for a file with no
/// checksum chunk or no seed, whose chunks stay as they were.
fn saved_checksum(
    world: &World<'_>,
    file: &[u8],
    players: &[u8],
) -> Result<Option<Vec<u8>>, String> {
    let (Ok(_), Ok((generic, _))) = (
        unpacked(file, scenario::ChunkKind::Checksum),
        unpacked(file, scenario::ChunkKind::Generic),
    ) else {
        return Ok(None);
    };
    let seed = scenario::small::read_generic(&generic).map_err(|e| format!("generic: {e:?}"))?;
    let fields = scenario::players_fields::read(players).map_err(|e| format!("players: {e:?}"))?;
    let names: Vec<Option<&[u8]>> =
        fields.players.iter().map(|p| Some(p.player.roster.name)).collect();
    let chunk = checksum_chunk(world, &names, seed)?;
    assert!(chunk.len() <= 64, "inside its room");
    Ok(Some(chunk))
}

/// How often [`players_saved`] doubles its room at most.
const DOUBLINGS_MAX: u32 = 6;

/// The players chunk `players` with the world's players and units over it
/// (`game::original::save_players`), in room that grows until it holds them: a game played on
/// from a small scenario soon has many times the units its file had.
fn players_saved(
    world: &World<'_>,
    players: &[u8],
) -> Result<(Vec<u8>, game::original::Saved), String> {
    let mut room = players.len() * 2 + (1 << 20);
    for _ in 0..=DOUBLINGS_MAX {
        let (mut scratch, mut out) = (vec![0u8; room], vec![0u8; room]);
        match game::original::save_players(world, players, &mut scratch, &mut out) {
            Ok(saved) => {
                out.truncate(saved.length as usize);
                assert_eq!(out.len(), saved.length as usize, "the whole chunk");
                return Ok((out, saved));
            }
            Err(scenario::Error::OutputSmall) => room *= 2,
            Err(error) => return Err(format!("players: {error:?}")),
        }
    }
    assert!(room > players.len(), "the room only grew");
    Err(format!("players: more than {} bytes", room / 2))
}

/// The ticks still owed (`EEPhysics+0xb8`) among a multiplayer chunk's counters from `+0xb4`.
const OWED_TICKS: usize = 1;
/// `EEPhysics+0xb4` among the counters: the ticks run, the dump's "Dumped on PT".
const TICKS_RUN: usize = 0;
/// The server's last granted physics tick (`+0x178`) among the communications words, the one of
/// them `EEPMultiplayerHelper::Restore` (0053e982) puts back: the current tick in every file.
const GRANTED_TICK: usize = 7;

/// `world` written over `file`, the scenario or saved game it started from, as the original's
/// saved game, with the `progress` of its triggers and the briefing's pages when it has any,
/// the person's selection and saved `groups`, or over the network everyone's
/// (`crate::control_groups`), and the `names` of players'
/// classes (`crate::given_names`), and the players as the set-up `seated` them. In the original's
/// own format the players are written from the world alone (`crate::saved_players`), and in an
/// older file's over its records; the units of players the file does not have are counted in the
/// second value.
pub fn save_over(
    world: &World<'_>,
    progress: Option<(&game::triggers::Triggers<'_>, &[String; 3])>,
    file: &[u8],
    ((groups, everyone), names, said, seated): (
        (&crate::control_groups::Groups, &[crate::control_groups::Held]),
        &crate::help_text::GivenNames,
        &crate::chat_history::History,
        &crate::saved_players::Players,
    ),
) -> Result<(Vec<u8>, u32), String> {
    let (players, version) = unpacked(file, scenario::ChunkKind::Players)?;
    let (out, unwritten) = if version == ORIGINAL_FORMAT {
        (crate::saved_players::written(world, &players, seated)?, 0)
    } else {
        let (out, saved) = players_saved(world, &players)?;
        (out, saved.unwritten)
    };
    let out = crate::control_groups::write(out, world, groups, everyone)?;
    let out = crate::given_names::write(out, names)?;
    let checksum = saved_checksum(world, file, &out)?;
    let effects = match unpacked(file, scenario::ChunkKind::Effects) {
        Ok((chunk, version)) => {
            Some(crate::original_effects::written(world, &out, (&chunk, version))?)
        }
        Err(_) => None,
    };
    let mut bodies = vec![(scenario::ChunkKind::Players, out)];
    bodies.extend(effects.map(|chunk| (scenario::ChunkKind::Effects, chunk)));
    bodies.extend(checksum.map(|chunk| (scenario::ChunkKind::Checksum, chunk)));
    // A scenario from before the world and multiplayer chunks has neither; the rest is kept.
    // In the original's own format both are written from the world and what the game holds
    // beside it; an older file's are written over in place, in its own layout.
    let machine =
        unpacked(file, scenario::ChunkKind::Other(8)).ok().and_then(|(chunk, version)| {
            let mut fields = scenario::physics_fields::read(&chunk, version).ok()?;
            // The count goes on from the file's, and the ticks it owed have run, so a game
            // loaded from this one owes none.
            let before = scenario::physics::read(&chunk, version).ok()?;
            fields.ee.physics_tick = game::original::physics_tick_since(world, &before);
            // The ticks run since the file was loaded: `+0xb4`, which a load restores and play
            // counts on, and the timer's (`+0x5c`), which starts again at 0 with the timer
            // (`RTSPhysics::HandleMessage` 005534f8).
            let ran = game::original::ticks_since(world, &before).unwrap_or(world.tick());
            fields.ee.counters[TICKS_RUN] = fields.ee.counters[TICKS_RUN].wrapping_add(ran);
            fields.rts.ticks_run = ran;
            fields.communications[GRANTED_TICK] = fields.ee.physics_tick;
            fields.ee.counters[OWED_TICKS] = 0;
            Some((fields, version))
        });
    if let Ok((mut chunk, version)) = unpacked(file, scenario::ChunkKind::World) {
        let read = scenario::world::read(&chunk, version).map_err(|e| format!("world: {e:?}"))?;
        // The zoom and the main form's bytes are the file's: the app does not hold them yet.
        let (zoom, interface) = (read.zoom, read.interface);
        match &machine {
            Some((fields, machine_version)) if version == ORIGINAL_FORMAT => {
                let beside = Beside { zoom, said, interface, machine: fields };
                chunk = world_chunk(world, &beside)?;
                assert_eq!(*machine_version, ORIGINAL_FORMAT, "one format a file");
            }
            _ => game::original::save_settings(world, &mut chunk, version)
                .map_err(|e| format!("world: {e:?}"))?,
        }
        bodies.push((scenario::ChunkKind::World, chunk));
    }
    if let Ok((mut chunk, version)) = unpacked(file, scenario::ChunkKind::Other(8)) {
        match &machine {
            Some((fields, _)) if version == ORIGINAL_FORMAT => {
                let beside = Beside { zoom: 1.0, said, interface: [0; 2], machine: fields };
                chunk = multiplayer_chunk(world, &beside);
            }
            _ => game::original::save_clock(world, &mut chunk, version)
                .map_err(|e| format!("multiplayer: {e:?}"))?,
        }
        bodies.push((scenario::ChunkKind::Other(8), chunk));
    }
    if unpacked(file, scenario::ChunkKind::Calamities).is_ok() {
        bodies.push((scenario::ChunkKind::Calamities, calamities_chunk(world)?));
    }
    if unpacked(file, scenario::ChunkKind::Environment).is_ok() {
        bodies.push((scenario::ChunkKind::Environment, environment_chunk(world)));
    }
    if let Some((triggers, pages)) = progress {
        let (chunk, _) = unpacked(file, scenario::ChunkKind::Scenario)?;
        let saved = crate::original_triggers::saved_chunk(triggers, world, pages, &chunk)?;
        bodies.push((scenario::ChunkKind::Scenario, saved));
    }
    let borrowed: Vec<(scenario::ChunkKind, &[u8])> =
        bodies.iter().map(|(kind, body)| (*kind, body.as_slice())).collect();
    let extra: usize = bodies.iter().map(|(_, body)| body.len()).sum();
    let mut written = vec![0u8; file.len() + extra + 4096];
    let length = scenario::replace_chunks(file, &borrowed, &mut written)
        .map_err(|e| format!("saved game: {e:?}"))?;
    written.truncate(length as usize);
    assert!(!written.is_empty(), "a header at least");
    assert!(scenario::Scenario::parse(&written).is_ok(), "the file reads back");
    Ok((written, unwritten))
}

/// A game to save in the original's format: the world and what the app holds beside it.
pub struct Save<'a> {
    pub world: &'a World<'a>,
    pub triggers: Option<&'a game::triggers::Triggers<'a>>,
    /// The scenario or saved game it started from, or [`fresh_source`]'s for a random map.
    pub source: &'a [u8],
    /// A random map's set-up and making.
    pub fresh: Option<&'a crate::save_options::Fresh>,
    /// The briefing's pages.
    pub pages: &'a [String; 3],
    /// Where the camera looks.
    pub looking: (f32, f32, f32),
    pub remembered: &'a [game::remembered::Remembered],
    pub groups: &'a crate::control_groups::Groups,
    /// Every player's lists in a game over the network, none in one played alone.
    pub everyone: Vec<crate::control_groups::Held>,
    pub names: &'a crate::help_text::GivenNames,
    pub said: &'a crate::chat_history::History,
    pub players: &'a crate::saved_players::Players,
}

impl Save<'_> {
    /// The whole file with its chunks not packed yet ([`packed`]), named `name` and saved at
    /// `seconds` since 1970 with the machine's `clock`, and how many units the file it is
    /// written over could not take ([`save_over`]).
    pub fn gathered(
        &self,
        name: &str,
        (seconds, clock): (u64, u32),
    ) -> Result<(Vec<u8>, u32), String> {
        let progress = self.triggers.map(|t| (t, self.pages));
        let beside = ((self.groups, &self.everyone[..]), self.names, self.said, self.players);
        let (bytes, unwritten) = save_over(self.world, progress, self.source, beside)?;
        let bytes = headed(&bytes, name, seconds)?;
        let bytes = crate::save_options::optioned(
            &bytes,
            self.world,
            (self.fresh, &self.players.sitting),
            clock,
        )?;
        let bytes = looking(bytes, self.looking)?;
        let generated = self.fresh.map(|f| &f.map);
        let bytes = mapped(&bytes, self.world, self.remembered, generated)?;
        assert!(!bytes.is_empty(), "a header at least");
        assert!(scenario::Scenario::parse(&bytes).is_ok(), "the file reads back");
        Ok((bytes, unwritten))
    }

    /// The whole file ([`Save::gathered`], packed).
    #[cfg(test)]
    pub fn written(&self, name: &str, saved: (u64, u32)) -> Result<(Vec<u8>, u32), String> {
        let (bytes, unwritten) = self.gathered(name, saved)?;
        Ok((packed(&bytes)?, unwritten))
    }
}

/// `file` with every chunk packed as the game packs its own (`scenario::write_packed`),
/// since that its loader takes a stored one is only likely, and a stored file is several times
/// as long.
pub fn packed(file: &[u8]) -> Result<Vec<u8>, String> {
    let error = |e: scenario::Error| format!("packing: {e:?}");
    let parsed = scenario::Scenario::parse(file).map_err(error)?;
    let mut bodies = Vec::new();
    for chunk in parsed.chunks() {
        let chunk = chunk.map_err(error)?;
        let mut body = vec![0u8; chunk.unpacked_bytes() as usize];
        chunk.read_into(&mut body).map_err(error)?;
        bodies.push((chunk, body));
    }
    let chunks: Vec<scenario::Chunk<'_>> =
        bodies.iter().map(|(chunk, body)| scenario::Chunk { body, ..*chunk }).collect();
    // A stream can outgrow its body by an eighth.
    let room = bodies.iter().map(|(_, b)| b.len() + b.len() / 4 + 64).sum::<usize>();
    let mut written = vec![0u8; parsed.header_bytes.len() + room + 4096];
    let length =
        scenario::write_packed(parsed.header_bytes, &chunks, &mut written).map_err(error)?;
    written.truncate(length as usize);
    assert_eq!(chunks.len(), bodies.len(), "a chunk a body");
    assert!(scenario::Scenario::parse(&written).is_ok(), "the file reads");
    Ok(written)
}

/// `file`, a saved game just written, with its header's words its own
/// (`BuildSavedGameDescription_005404a1`): the name of the file it goes to (`GetSaveTextName`
/// 005401a5), "No game description provided.", the names of the players in use in order with a
/// space between, and the date (`quick_save::asctime`). Without this the header still named the
/// scenario the game came from. The rest of the header stays: the scenario's texts are the
/// manager's, and the options are the game's **[port: the format too, which the port writes as
/// the file had it where the original writes its own]**.
pub fn headed(file: &[u8], name: &str, seconds: u64) -> Result<Vec<u8>, String> {
    let (chunk, _) = unpacked(file, scenario::ChunkKind::Players)?;
    let mut names = Vec::new();
    let mut each = |p: scenario::players::Player<'_>| names.push((p.index, p.name.to_vec()));
    let summary = scenario::players::read(&chunk, &mut each, &mut |_| {})
        .map_err(|e| format!("players: {e:?}"))?;
    names.retain(|(index, _)| *index >= 1 && *index < summary.players_in_use);
    let joined = names.into_iter().map(|(_, name)| name).collect::<Vec<_>>().join(&b' ');
    let date = crate::quick_save::asctime(seconds);
    let name: Vec<u8> = name.chars().map(|c| u8::try_from(u32::from(c)).unwrap_or(b'?')).collect();
    let parsed = scenario::Scenario::parse(file).map_err(|e| format!("saved game: {e:?}"))?;
    let mut header =
        scenario::header::read(parsed.header_bytes).map_err(|e| format!("header: {e:?}"))?;
    (header.name, header.description) = (&name, NO_DESCRIPTION);
    (header.players, header.date) = (&joined, date.as_bytes());
    let added = name.len() + joined.len() + date.len() + NO_DESCRIPTION.len();
    let mut bytes = vec![0u8; parsed.header_bytes.len() + added + 64];
    let length =
        scenario::header::write(&header, &mut bytes).map_err(|e| format!("header: {e:?}"))?;
    bytes.truncate(length as usize);
    let mut written = vec![0u8; file.len() + bytes.len()];
    let length = scenario::replace_header(file, &bytes, &mut written)
        .map_err(|e| format!("saved game: {e:?}"))?;
    written.truncate(length as usize);
    assert!(scenario::Scenario::parse(&written).is_ok(), "the file reads back");
    assert!(date.ends_with('\n'), "asctime's line");
    Ok(written)
}

/// `file`, a saved game just written, with its camera chunk the point `camera` looks at
/// (`BuildSaveGamePersistentList_0054020b`, `CameraKeyLerpOffset_0051d56a`), where the game
/// opens when it is loaded (`crate::camera_start`). A file with no camera chunk stays as it was.
pub fn looking(file: Vec<u8>, camera: (f32, f32, f32)) -> Result<Vec<u8>, String> {
    if unpacked(&file, scenario::ChunkKind::Camera).is_err() {
        return Ok(file);
    }
    let mut chunk = [0u8; 12];
    scenario::small::write_camera([camera.0, camera.1, camera.2], &mut chunk)
        .map_err(|e| format!("camera: {e:?}"))?;
    let mut written = vec![0u8; file.len() + 64];
    let chunks = [(scenario::ChunkKind::Camera, &chunk[..])];
    let length = scenario::replace_chunks(&file, &chunks, &mut written)
        .map_err(|e| format!("saved game: {e:?}"))?;
    written.truncate(length as usize);
    assert!(scenario::Scenario::parse(&written).is_ok(), "the file reads back");
    assert!(written.len() <= file.len() + 64, "twelve bytes for twelve");
    Ok(written)
}

/// `file`, a saved game just written, with its map chunk the world's and the players' `memory`
/// on its tiles (`crate::original_map`), a random map's made as the original makes it
/// (`generated`).
pub fn mapped(
    file: &[u8],
    world: &World<'_>,
    memory: &[game::remembered::Remembered],
    generated: Option<&crate::original_map::Generated>,
) -> Result<Vec<u8>, String> {
    let source = match generated {
        Some(_) => None,
        None => Some(unpacked(file, scenario::ChunkKind::Map)?),
    };
    let source = source.as_ref().map(|(chunk, version)| (&chunk[..], *version));
    let chunk = crate::original_map::saved_chunk(world, memory, source, generated)?;
    let mut written = vec![0u8; file.len() + chunk.len() + 4096];
    let chunks = [(scenario::ChunkKind::Map, &chunk[..])];
    let length = scenario::replace_chunks(file, &chunks, &mut written)
        .map_err(|e| format!("saved game: {e:?}"))?;
    written.truncate(length as usize);
    assert!(scenario::Scenario::parse(&written).is_ok(), "the file reads back");
    assert!(!chunk.is_empty(), "a map");
    Ok(written)
}

/// What a game holds beside its world that the small chunks of its saved game write
/// (`BuildSaveGamePersistentList_0054020b`): the camera's zoom (`DAT_00918db0`), the chat log's lines, the main form's two bytes and this
/// machine's physics and communications (`game::original::multiplayer_fields`).
pub struct Beside<'a> {
    pub zoom: f32,
    pub said: &'a crate::chat_history::History,
    pub interface: [u8; 2],
    pub machine: &'a scenario::physics_fields::Fields,
}

/// The generic chunk (kind 2, `EEPTGeneric::Save` 005398c9): the map seed.
#[cfg(test)]
pub fn generic_chunk(map_seed: u32) -> Vec<u8> {
    let mut chunk = vec![0u8; 4];
    let length = scenario::small::write_generic(map_seed, &mut chunk).expect("room");
    assert_eq!(length, 4, "one word");
    assert_eq!(chunk, map_seed.to_le_bytes(), "the seed");
    chunk
}

/// The checksum chunk (kind 1) of `world` with its players named `names`, a slot the original
/// holds no player in `None` (`World::write_saved_checksum`).
pub fn checksum_chunk(
    world: &World<'_>,
    names: &[Option<&[u8]>],
    map_seed: u32,
) -> Result<Vec<u8>, String> {
    let mut chunk = vec![0u8; 64];
    let length = world
        .write_saved_checksum(names, map_seed, &mut chunk)
        .map_err(|e| format!("checksum: {e:?}"))?;
    chunk.truncate(length as usize);
    assert_eq!(chunk.len(), 14, "a byte, a count, an empty name and a word");
    assert!(names.len() <= game::world::PLAYER_COUNT_MAX, "a player per slot");
    Ok(chunk)
}

/// The environment chunk (kind 12) from the world alone: a new manager's fields
/// (`scenario::small::new_environment`, no storms, which the retail game never makes, both
/// colours white and `+0x50` 0) with the world's clouds over them
/// (`game::environment::Environment::saved_over`). `+0x50` is never set by the constructor, so
/// the original writes whatever its memory held there **[sure: one of the user's 52 saves holds
/// an arbitrary word]**, which no world can know.
pub fn environment_chunk(world: &World<'_>) -> Vec<u8> {
    let new = scenario::small::new_environment();
    let fresh = scenario::small::read_environment(&new).expect("a new manager reads");
    let mut chunk = vec![0u8; new.len()];
    let saved = world.environment().saved_over(&fresh);
    let length = scenario::small::write_environment(&saved, &mut chunk).expect("room");
    assert_eq!(length as usize, new.len(), "no storms");
    assert_eq!(saved.storms.count(), 0, "none");
    chunk
}

/// The calamities chunk (kind 11) from the world (`World::save_calamities`).
pub fn calamities_chunk(world: &World<'_>) -> Result<Vec<u8>, String> {
    let mut chunk = vec![0u8; CALAMITIES_BYTES_MAX];
    let length = world.save_calamities(&mut chunk).map_err(|e| format!("calamities: {e:?}"))?;
    chunk.truncate(length as usize);
    assert!(chunk.len() >= 8, "two counts at least");
    assert_eq!(chunk.len(), length as usize, "within the room");
    Ok(chunk)
}

/// The world chunk (kind 7) from the world and what the game holds beside it
/// (`EEPWorldHelper::Save` 0053feb8, `scenario::world::write_parts`): the world's teams in their
/// order and its settings, the zoom, the chat log's lines and the main form's bytes.
pub fn world_chunk(world: &World<'_>, beside: &Beside<'_>) -> Result<Vec<u8>, String> {
    let played = game::original::played(world);
    let teams = world.teams().all();
    let team = |index: u32, members: &mut [u32; scenario::world::MEMBER_COUNT_MAX as usize]| {
        let team = &teams[index as usize];
        let mut count = 0u32;
        for (slot, member) in members.iter_mut().zip(team.members()) {
            *slot = u32::from(member);
            count += 1;
        }
        count
    };
    let marks = beside.said.marks();
    let entry = |line: u32| {
        let marks = &marks[line as usize];
        scenario::world::Entry {
            first: marks.kind,
            label: &marks.label,
            colour: marks.colour,
            text: &marks.words,
            last: marks.shown,
        }
    };
    let parts = scenario::world::Parts {
        team_count: u32::try_from(teams.len()).map_err(|e| e.to_string())?,
        team: &team,
        zoom: beside.zoom,
        entry_count: u32::try_from(marks.len()).map_err(|e| e.to_string())?,
        entry: &entry,
        interface: beside.interface,
    };
    let lines: usize = marks.iter().map(|m| 32 + m.label.len() + m.words.len()).sum();
    let room = 64 + teams.len() * 4 * 18 + lines;
    let mut chunk = vec![0u8; room];
    let length =
        scenario::world::write_parts(&played, &parts, &mut chunk).map_err(|e| format!("{e:?}"))?;
    chunk.truncate(length as usize);
    assert!(scenario::world::read(&chunk, ORIGINAL_FORMAT).is_ok(), "reads back");
    assert!(marks.len() <= crate::chat_history::ENTRIES_MAX, "a bounded history");
    Ok(chunk)
}

/// The multiplayer chunk (kind 8) from the world and this machine's physics and
/// communications (`game::original::multiplayer_fields`).
pub fn multiplayer_chunk(world: &World<'_>, beside: &Beside<'_>) -> Vec<u8> {
    let fields = game::original::multiplayer_fields(world, beside.machine);
    let mut chunk = vec![0u8; 256];
    let length = scenario::physics_fields::write(&fields, &mut chunk).expect("room");
    chunk.truncate(length as usize);
    assert_eq!(chunk.len(), 140, "the format's 140 bytes");
    assert_eq!(chunk[..4], world.random_state().to_le_bytes(), "the generator first");
    chunk
}

/// This machine's physics for a game with no file to take them from: the fields every one of
/// the user's saves agrees on (`+0x2c` and `+0x64` set, `+0x68` and `+0x69` 0 and 1), the
/// timer's run count and the physics tick at the world's tick, and the rest 0. The real-time
/// stamps (`+0xa8`, `+0xac`), the counters `+0xb4..+0xc8` and the communications words are each
/// machine's own (`notes/saved-games-format.md` 6) **[port: 0, as no peer's]**.
pub fn fresh_machine(world: &World<'_>) -> scenario::physics_fields::Fields {
    use scenario::physics_fields::{EePhysics, Fields, RtsPhysics};
    let rts = RtsPhysics {
        random_state: world.random_state(),
        word_28: 0,
        byte_2c: 1,
        seconds_per_tick: 0.0,
        interval_milliseconds: 0,
        rate: 0,
        ticks_run: world.tick(),
        word_64: 1,
        bytes_68: [0, 1],
    };
    let ee = EePhysics {
        physics_tick: world.tick(),
        floats_84: [0.0; 4],
        milliseconds_per_tick: 0.0,
        times: [0; 2],
        counters: [world.tick(), 0, 0, 0, 0, 0],
        game_milliseconds: 0.0,
        words_d8: [0; 2],
        byte_e0: 0,
        float_9c: 0.0,
        bytes_e3: [0; 3],
        byte_e6: Some(0),
    };
    let machine = Fields { rts, ee, communications: [0, 0, 0, 0, 0, 0, 0, world.tick()] };
    assert_eq!(machine.ee.physics_tick, world.tick(), "the world's tick");
    assert!(machine.ee.byte_e6.is_some(), "the format's last byte");
    machine
}

/// The effects chunk of a game with nothing to keep (`EEEffectManager::Save` 004fc803): the
/// next id, no effects and no ids. [`save_over`] adds the Farms' (`crate::original_effects`).
const NO_EFFECTS: [u8; 12] = [0; 12];

/// The chunks of a saved game in the original's order (`BuildSaveGamePersistentList_0054020b`,
/// as every file the user's games wrote holds them).
const ORDER: [scenario::ChunkKind; 11] = [
    scenario::ChunkKind::Checksum,
    scenario::ChunkKind::Generic,
    scenario::ChunkKind::Map,
    scenario::ChunkKind::Camera,
    scenario::ChunkKind::Scenario,
    scenario::ChunkKind::Effects,
    scenario::ChunkKind::Environment,
    scenario::ChunkKind::Players,
    scenario::ChunkKind::World,
    scenario::ChunkKind::Other(8),
    scenario::ChunkKind::Calamities,
];

/// The file a game with none of its own (a random map) is saved over: every chunk in the
/// original's order, the generator's `map_seed`, the players blank, no triggers and no effects,
/// and the rest from the world, so that [`save_over`], [`headed`] and [`looking`] write the game
/// into it as they write a scenario's. Its map chunk is empty, for [`mapped`] writes a random
/// map's from the world and its making alone; every chunk is stored, for the game's own is
/// packed when it is whole ([`packed`]).
pub fn fresh_source(world: &World<'_>, map_seed: u32) -> Result<Vec<u8>, String> {
    let error = |e: scenario::Error| format!("a new saved game: {e:?}");
    let mut players = vec![0u8; scenario::blank::players_bytes() as usize];
    let in_use = u32::from(world.player_count()).max(2);
    let length = scenario::blank::players_chunk(in_use, &[], &mut players).map_err(error)?;
    players.truncate(length as usize);
    let said = crate::chat_history::History::new();
    let machine = fresh_machine(world);
    let beside = Beside { zoom: 1.0, said: &said, interface: [0; 2], machine: &machine };
    let mut camera = [0u8; 12];
    scenario::small::write_camera([0.0, 0.0, 0.0], &mut camera).map_err(error)?;
    let body = |kind: scenario::ChunkKind| -> Result<Vec<u8>, String> {
        Ok(match kind {
            scenario::ChunkKind::Checksum => checksum_chunk(world, &[], map_seed)?,
            scenario::ChunkKind::Generic => map_seed.to_le_bytes().to_vec(),
            scenario::ChunkKind::Map => Vec::new(),
            scenario::ChunkKind::Camera => camera.to_vec(),
            scenario::ChunkKind::Scenario => crate::editor::triggers::empty_chunk(),
            scenario::ChunkKind::Effects => NO_EFFECTS.to_vec(),
            scenario::ChunkKind::Environment => environment_chunk(world),
            scenario::ChunkKind::Players => players.clone(),
            scenario::ChunkKind::World => world_chunk(world, &beside)?,
            scenario::ChunkKind::Other(8) => multiplayer_chunk(world, &beside),
            _ => calamities_chunk(world)?,
        })
    };
    let bodies: Vec<(scenario::ChunkKind, Vec<u8>)> =
        ORDER.iter().map(|kind| body(*kind).map(|b| (*kind, b))).collect::<Result<_, _>>()?;
    let mut header = vec![0u8; scenario::blank::HEADER_BYTES_MAX as usize];
    let length = scenario::blank::header(b"", &ORDER, &mut header).map_err(error)?;
    header.truncate(length as usize);
    let (major, minor) = ORIGINAL_FORMAT;
    let chunks: Vec<scenario::Chunk<'_>> = bodies
        .iter()
        .map(|(kind, body)| scenario::Chunk { major, minor, kind: *kind, body })
        .collect();
    let room = header.len() + bodies.iter().map(|(_, b)| b.len() + 64).sum::<usize>() + 4096;
    let mut file = vec![0u8; room];
    let length = scenario::write(&header, &chunks, &mut file).map_err(error)?;
    file.truncate(length as usize);
    assert!(scenario::Scenario::parse(&file).is_ok(), "the file reads");
    assert_eq!(chunks.len(), ORDER.len(), "every chunk");
    Ok(file)
}

/// The format the original's base 1.13 writes every chunk in (`WriteSaveGame` 0054086a:
/// `DAT_0082c90c`, `DAT_0082c910`).
pub const ORIGINAL_FORMAT: (u32, u32) = (0, 231);

/// What every saved game's header gives for its description (008ab41c).
const NO_DESCRIPTION: &[u8] = b"No game description provided.";

#[cfg(test)]
mod tests {
    use game::parity::OriginalCounters;

    /// With the user's data, the header of Waterloo saved as a game: its file's name, the
    /// original's description, the players in use by name and the date, the rest as it was.
    #[test]
    fn a_saved_game_s_header_is_its_own() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let Ok(file) = std::fs::read(root.join(crate::triggers::WATERLOO)) else {
            eprintln!("no game data; skipping");
            return;
        };
        let saved = super::headed(&file, "QuickSave 1.ees", 1_709_212_025).unwrap();
        let looked = super::looking(saved.clone(), (30.25, 41.5, 1.0)).unwrap();
        assert_eq!(
            crate::camera_start::of_file(&looked, 1, false),
            Some(crate::camera_start::Start::At((30.25, 41.5))),
            "loaded, it opens where it was looked at"
        );
        let header = |bytes: &[u8]| {
            let parsed = scenario::Scenario::parse(bytes).unwrap();
            let read = scenario::header::read(parsed.header_bytes).unwrap();
            let words = [read.name, read.description, read.players, read.date];
            let rest = (read.options.words, read.texts.map(<[u8]>::to_vec), read.word_4ec);
            (words.map(|w| String::from_utf8_lossy(w).into_owned()), rest)
        };
        let ((words, rest), (_, before)) = (header(&saved), header(&file));
        assert_eq!(words[0], "QuickSave 1.ees");
        assert_eq!(words[1], "No game description provided.");
        assert!(words[2].contains(' ') && !words[2].ends_with(' '), "several names: {}", words[2]);
        assert_eq!(words[3], "Thu Feb 29 13:07:05 2024\n");
        assert_eq!(rest, before, "nothing else");
        let chunk = |bytes: &[u8]| super::unpacked(bytes, scenario::ChunkKind::Players).unwrap();
        assert_eq!(chunk(&saved), chunk(&file), "the chunks as they were");
    }

    /// Checks the map chunk of `written`: every counter and lowest corner is the world's, and
    /// every player's memory of a unit lies on its tiles.
    fn map_written_back(
        world: &game::world::World<'_>,
        memory: &[game::remembered::Remembered],
        written: &[u8],
    ) {
        let (chunk, version) = super::unpacked(written, scenario::ChunkKind::Map).unwrap();
        let map = scenario::map::Map::parse_versioned(&chunk, version).unwrap();
        let (mut counters, mut seen) = (0u32, 0u32);
        map.counters(&mut |x, y, player, counter| {
            if player < world.map().players() && world.map().tile(x, y).is_some() {
                assert_eq!(counter, world.map().visibility(player, x, y), "({x}, {y})");
                counters += 1;
            }
        });
        map.tiles(&mut |tile| {
            if world.map().tile(tile.x, tile.y).is_some() {
                let lowest = world.map().lowest(tile.x, tile.y);
                assert_eq!(tile.elevation.to_bits(), lowest.to_bits(), "its lowest corner");
            }
        });
        let mut found = std::collections::BTreeSet::new();
        map.doppelgangers(&mut |d| {
            found.insert((d.unit_id, d.player));
            seen += 1;
        });
        let kept: std::collections::BTreeSet<(u32, i32)> = memory
            .iter()
            .filter(|e| world.look_up(e.id).is_some())
            .map(|e| (e.id, i32::from(e.player)))
            .collect();
        assert_eq!(found, kept, "what each player remembers");
        assert!(counters > 0, "something explored");
        assert!(seen as usize >= kept.len(), "one a memory at least");
    }

    /// Remembered units made by hand from Waterloo's own, several on a tile, of both kinds, some
    /// past the map's edge and one the world no longer has, are written in the order they are
    /// remembered: the complex ones on their low corner alone, as the original's load lays them on
    /// the rest and its shutdown fails on a second copy, and the plain ones on each tile.
    #[test]
    fn remembered_units_are_written_on_their_tiles() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let path = root.join(crate::triggers::WATERLOO);
        if !path.exists() || !root.join("game/data/db").exists() {
            eprintln!("no game data; skipping");
            return;
        }
        let file = std::fs::read(path).unwrap();
        let mut simulation = crate::sim::Sim::load(&root, &file).unwrap();
        let world = simulation.world().unwrap();
        let side = u16::try_from(world.map().side()).unwrap();
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "on the map")]
        let whole = |at: f32| at as u16;
        let small = |n: u16| u8::try_from(n).unwrap();
        let mut memory = Vec::new();
        for (at, unit) in (0u16..).zip(world.units().iter().filter(|u| u.alive).take(600)) {
            let own = (whole(unit.x), whole(unit.y));
            let tile = match at % 4 {
                0 => own,
                1 => (side / 2 + at % 3, side / 2),
                2 => (side - 2, at % side),
                _ => (at % side, side / 2),
            };
            memory.push(game::remembered::Remembered {
                id: if at == 7 { u32::MAX - 1 } else { unit.id },
                player: 1 + small(at % 5),
                health: u32::from(at),
                scale: 1.0,
                yaw: f32::from(at) / 100.0,
                complex: at % 3 != 0,
                tile,
                size: 1 + small(at % 5),
                runway: (at % 11 == 0).then_some(small(at % 4)),
                ..Default::default()
            });
        }
        let written = super::mapped(&file, &world, &memory, None).unwrap();
        let (chunk, version) = super::unpacked(&written, scenario::ChunkKind::Map).unwrap();
        let map = scenario::map::Map::parse_versioned(&chunk, version).unwrap();
        let mut found = std::collections::BTreeMap::<(u32, u32), Vec<(u32, i32, bool)>>::new();
        scenario::map_fields::doppelgangers(&map, &mut |x, y, d| {
            found.entry((x, y)).or_default().push((d.unit_id, d.player, d.complex.is_some()));
        });
        let mut kept = std::collections::BTreeMap::<(u32, u32), Vec<(u32, i32, bool)>>::new();
        for entry in memory.iter().filter(|e| world.look_up(e.id).is_some()) {
            entry.tiles(&mut |x, y| {
                let written = !entry.complex || (x, y) == entry.corner();
                if written && world.map().tile(x, y).is_some() {
                    let record = (entry.id, i32::from(entry.player), entry.complex);
                    kept.entry((x, y)).or_default().push(record);
                }
            });
        }
        assert_eq!(found, kept, "each on its tiles, in order");
        assert!(kept.values().any(|on| on.len() > 1), "several on a tile");
        assert!(kept.len() > 200, "the plain ones on more tiles than one");
    }

    /// Waterloo made a saved game ninety seconds in (its multiplayer chunk's clock set) and
    /// resumed, played twenty ticks more, written over that file as the original's saved game
    /// and resumed from what was written: the clock is where play left it, every living unit is
    /// back with its id, and the checksum chunk holds the word of the game as it was saved.
    #[test]
    fn a_game_writes_over_its_file_and_resumes() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let path = root.join(crate::triggers::WATERLOO);
        if !path.exists() || !root.join("game/data/db").exists() {
            eprintln!("no game data; skipping");
            return;
        }
        let path = path.to_str().unwrap();
        let file = std::fs::read(path).unwrap();
        let (mut physics, version) = super::unpacked(&file, scenario::ChunkKind::Other(8)).unwrap();
        scenario::physics::set_game_milliseconds(&mut physics, version, 90_000.0).unwrap();
        scenario::physics::set_physics_tick(&mut physics, version, 5_000).unwrap();
        scenario::physics::set_owed_ticks(&mut physics, version, 1).unwrap();
        let mut saved = vec![0u8; file.len() + physics.len()];
        let bodies = [(scenario::ChunkKind::Other(8), &physics[..])];
        let length = scenario::replace_chunks(&file, &bodies, &mut saved).unwrap();
        saved.truncate(length as usize);
        let mut simulation = crate::sim::Sim::load(&root, &saved).unwrap();
        simulation.resume_saved_game(&saved).unwrap();
        let mut world = simulation.world().unwrap();
        // The network's rate of the moment is another than the one the file's clock was read at.
        world.set_tick_rate(15);
        for _ in 0..20 {
            world.step();
        }
        // Three of the person's units selected, the first of them group 3, with one dead id that
        // the save leaves out.
        let of_mine = world.units().iter().filter(|u| u.alive && u.owner == 1 && u.hit_points > 0);
        let mine: Vec<u32> = of_mine.take(3).map(|u| u.id).collect();
        let mut groups = crate::control_groups::Groups { player: 1, ..Default::default() };
        groups.selected = [&mine[..], &[u32::MAX - 1]].concat();
        groups.groups[2].push(mine[0]);
        let names = crate::help_text::GivenNames::new();
        let said = crate::chat_history::History::new();
        let seated = crate::saved_players::Players { local: 1, ..Default::default() };
        let (written, unwritten) =
            super::save_over(&world, None, &saved, ((&groups, &[]), &names, &said, &seated))
                .unwrap();
        let mut memory = crate::scene::Remembered::new();
        memory.update(&world);
        let written = super::mapped(&written, &world, memory.all(), None).unwrap();
        map_written_back(&world, memory.all(), &written);
        let (held, _) = super::unpacked(&written, scenario::ChunkKind::Players).unwrap();
        let read = crate::control_groups::read(&held, 1).unwrap();
        assert_eq!((&read.selected, &read.groups[2]), (&mine, &mine[..1].to_vec()), "back");
        assert!(read.groups[0].is_empty(), "none saved under 1");
        let (players, _) = super::unpacked(&written, scenario::ChunkKind::Players).unwrap();
        let (checksum, _) = super::unpacked(&written, scenario::ChunkKind::Checksum).unwrap();
        let expected = super::saved_checksum(&world, &saved, &players).unwrap();
        assert_eq!(Some(checksum), expected, "the checksum chunk of the game as saved");
        let (tick, clock) = (world.tick(), world.now_milliseconds());
        let ids: Vec<u32> = world.units().iter().filter(|u| u.alive).map(|u| u.id).collect();
        assert_eq!(tick, 1220, "ninety seconds of 75 ms ticks and twenty more");
        assert_eq!(unwritten, 0, "every unit is written");
        let (physics, version) = super::unpacked(&written, scenario::ChunkKind::Other(8)).unwrap();
        let physics = scenario::physics::read(&physics, version).unwrap();
        assert_eq!((physics.physics_tick, physics.owed_ticks), (5_020, 0), "counted on, all run");
        assert_eq!((physics.ticks_run, physics.interval_milliseconds), (20, 66), "since the load");
        assert_eq!(physics.communications[7], 5_020, "the server's last granted tick");
        let mut resumed = crate::sim::Sim::load(&root, &written).unwrap();
        resumed.resume_saved_game(&written).unwrap();
        let world = resumed.world().unwrap();
        // Its own ticks are of 50 ms again, so the clock is compared and not the count.
        assert!(world.now_milliseconds().abs_diff(clock) <= 50, "the clock where play left it");
        let back: Vec<u32> = world.units().iter().filter(|u| u.alive).map(|u| u.id).collect();
        assert_eq!(back.len(), ids.len(), "every living unit");
        assert!(back.iter().all(|id| ids.contains(id)), "with its id");
    }

    /// A game over the network is saved with every player's selection and saved groups, those past
    /// the digits too, and a load gives each back on every machine: the units selected in the
    /// world, and the group recalled by the first message its player sends (0x84), with no
    /// selection sent before it. A unit the file does not hold is left out.
    #[test]
    fn a_network_games_save_keeps_everyones_groups() {
        use crate::control_groups::{Groups, Held};
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let path = root.join(crate::triggers::WATERLOO);
        if !path.exists() || !root.join("game/data/db").exists() {
            eprintln!("no game data; skipping");
            return;
        }
        let file = std::fs::read(path).unwrap();
        let mut sim = crate::sim::Sim::load(&root, &file).unwrap();
        let mut world = sim.world().unwrap();
        for (player, value) in [(1, 3), (2, 5)] {
            let action = game::command::Action::GroupFormation { message: 0x78, value };
            let command =
                game::command::Command { tick: world.tick(), player, sequence: 0, action };
            world.submit(command).unwrap();
        }
        world.step();
        let of = |player: u8| -> Vec<u32> {
            let own = world.units().iter().filter(|u| u.alive && !u.held && u.owner == player);
            own.filter(|u| u.hit_points > 0).take(3).map(|u| u.id).collect()
        };
        let mut everyone: Vec<Held> = Vec::new();
        for player in [1u8, 2] {
            let units = of(player);
            assert_eq!(units.len(), 3, "units to select");
            let mut lists = vec![Vec::new(); 21];
            lists[0] = vec![units[2], u32::MAX - 1, units[0]];
            lists[1 + 12] = vec![units[1], units[2]];
            everyone.push(Held { player, lists });
        }
        let (players, _) = super::unpacked(&file, scenario::ChunkKind::Players).unwrap();
        let out =
            crate::control_groups::write(players, &world, &Groups::default(), &everyone).unwrap();
        let mut saved = vec![0u8; file.len() + out.len()];
        let bodies = [(scenario::ChunkKind::Players, &out[..])];
        let length = scenario::replace_chunks(&file, &bodies, &mut saved).unwrap();
        saved.truncate(length as usize);
        let mut sim = crate::sim::Sim::load(&root, &saved).unwrap();
        let world = sim.world().unwrap();
        let mut selections = Box::<lockstep::original_orders::Selections>::default();
        selections.follow(&world);
        for held in &everyone {
            let (first, group) = (&held.lists[0], &held.lists[13]);
            assert_eq!(world.selection(held.player), [first[0], first[2]], "selected again");
            assert_eq!(selections.selected(held.player), world.selection(held.player));
            assert_eq!(selections.saved(held.player, 12), &group[..], "the group again");
            let mut actions = lockstep::original_orders::NO_ACTIONS;
            let recall = [0, 0x84, 0xff, held.player, 0, 12, 0];
            selections.apply(held.player, &recall, &mut actions).unwrap();
            assert_eq!(selections.selected(held.player), &group[..], "and recalled");
        }
        let mut mine = crate::select::Selection::new(2);
        mine.take_formation(&world);
        assert_eq!(mine.formation, 5, "the button the save had pressed");
        let again = crate::control_groups::everyone(&selections, &world);
        assert_eq!(again[2].lists[13], everyone[1].lists[13], "and saved again");
    }

    /// A random map (Plains, the smallest, epoch 5) played two hundred ticks is written as the
    /// original's saved game from the world alone (`fresh_source`, then the same writers as a
    /// scenario's) and resumed from what was written: the clock is where play left it and every
    /// living unit is back with its id and owner.
    #[test]
    fn a_random_map_saves_as_the_original_s_and_resumes() {
        random_map_round_trip(0);
    }

    /// The same with one citizen told, shift held, to walk to five thousand places: more than
    /// any bound the port had, where the original's file and its queue have none
    /// (`LoadGoalQueues_005f5bad`, `AppendGoal_004412d4`). The original's saved game and the
    /// port's own each give the citizen every goal back in order, and the checksum of the world
    /// saved. All of it runs on a stack like the main thread's, where the app plays and saves.
    #[test]
    fn five_thousand_goals_are_saved_in_both_formats() {
        const STACK_BYTES: usize = (8 << 20) - (512 << 10);
        let thread = std::thread::Builder::new().stack_size(STACK_BYTES);
        thread.spawn(|| random_map_round_trip(5000)).unwrap().join().unwrap();
    }

    /// Player 1's first citizen is given `goals` places to walk to, one behind the other;
    /// returns it.
    fn walks_queued(world: &mut game::world::World<'_>, goals: u32) -> u32 {
        use game::command::{Action, Command, Queued};
        let citizen = |u: &&game::units::Unit| {
            let class = world.kind(u.owner, u.class).unit_class;
            u.alive && u.owner == 1 && class == game::units::CITIZEN_CLASS
        };
        let unit = world.units().iter().find(citizen).unwrap().id;
        for at in 0..goals {
            // Neighbours differ, so one lost or out of its place shows.
            let tile = |n: u32| u16::try_from(20 + n).unwrap();
            let order = Queued::Move { goal: (tile(at % 31), tile(at % 29)) };
            let action = Action::Queue { unit, order };
            let command = Command { tick: world.tick(), player: 1, sequence: at, action };
            world.submit(command).unwrap();
            if at % 500 == 499 {
                world.step();
            }
        }
        world.step();
        let held = world.goals_queued(world.unit(unit).unwrap()).len();
        assert!(held + 50 > goals as usize, "nearly all still wait: {held}");
        unit
    }

    fn random_map_round_trip(goals: u32) {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        if !root.join(crate::skirmish::SCRIPTS).exists() || !root.join("game/data/db").exists() {
            eprintln!("no game data; skipping");
            return;
        }
        let choices = crate::skirmish::choices(&root).unwrap();
        let mut built = crate::setup::Setup::new(choices.clone(), 11);
        built.settings.map_size = 0;
        built.set_epoch_start(5);
        let types = crate::skirmish::map_types(&root);
        let plains = types.iter().position(|t| t == "Plains").unwrap();
        built.settings.map_type = u16::try_from(plains).unwrap();
        let seed = built.settings.seed;
        // As a LAN room leaves a computer's: the game gives it the first colour nobody holds.
        built.settings.slots[1].colour = 0;
        let skirmish = crate::skirmish::build(&root, &built.settings, &choices).unwrap();
        let mut simulation = crate::sim::Sim::generated(&root, skirmish).unwrap();
        let made = simulation.skirmish().unwrap();
        let scene = crate::scene::World::generated(&root, made).unwrap();
        let fresh = crate::save_options::fresh_of(made, &scene.shading, 1, false);
        let labels = simulation.player_labels();
        let data = crate::sim::computer_data(&root).unwrap();
        let difficulty = simulation.difficulty();
        let mut world = simulation.world().unwrap();
        let mut thinking = crate::sim::computers_for((&world, &data), 1 << 1, difficulty);
        for _ in 0..200 {
            thinking.step(&mut world);
            world.step();
        }
        let walker = (goals > 0).then(|| walks_queued(&mut world, goals));
        let source = super::fresh_source(&world, seed).unwrap();
        let groups = crate::control_groups::Groups { player: 1, ..Default::default() };
        let names = crate::help_text::GivenNames::new();
        let said = crate::chat_history::History::new();
        let named = crate::saved_players::of_set_up(&world, &labels, &fresh.colours, 1 << 1);
        let thinkers =
            crate::saved_players::Thinkers { data: data.clone(), people: 1 << 1, difficulty };
        let seated = crate::saved_players::Players {
            local: 1,
            named: Some(named),
            thinkers: Some(thinkers),
            sitting: Vec::new(),
            purchase_window: [1, 0],
        };
        let (written, unwritten) =
            super::save_over(&world, None, &source, ((&groups, &[]), &names, &said, &seated))
                .unwrap();
        let written = super::headed(&written, "Random.ees", 1_709_212_025).unwrap();
        let written =
            crate::save_options::optioned(&written, &world, (Some(&fresh), &[]), 7).unwrap();
        let written = super::looking(written, (10.0, 10.0, 0.4)).unwrap();
        let mut memory = crate::scene::Remembered::new();
        memory.update(&world);
        // The map chunk needs no file: it is the one written over the blank map.
        let sides = world.map().sides();
        let mut blank = vec![0u8; scenario::blank::map_bytes(sides.0, sides.1).unwrap() as usize];
        let length = scenario::blank::map_chunk(sides, 0, 0, &|_, _| 0, &mut blank).unwrap();
        blank.truncate(length as usize);
        let chunk = |from| {
            crate::original_map::saved_chunk(&world, memory.all(), from, Some(&fresh.map)).unwrap()
        };
        assert!(
            chunk(None) == chunk(Some((&blank, super::ORIGINAL_FORMAT))),
            "with a blank map or none"
        );
        let written = super::mapped(&written, &world, memory.all(), Some(&fresh.map)).unwrap();
        let parsed = scenario::Scenario::parse(&written).unwrap();
        // The header is the game's: the person's block local and seated, so that the original's
        // room seats a person in it to resume (`lockstep::original_lobby::file_players`).
        let header = scenario::header::read(parsed.header_bytes).unwrap();
        let blocks = &header.options.players;
        assert_eq!((blocks[0].word_0, blocks[0].flags), (1, [1, 0, 0]), "the person's block");
        assert_eq!((blocks[1].word_0, blocks[1].words[1]), (0, 1), "the computer's own colour");
        assert_eq!(header.options.words[4], 5, "the starting epoch");
        assert_eq!(header.word_4ec, 7, "the clock as it was asked for");
        let kinds = core::array::from_fn(|at| blocks[at].word_0);
        let free = core::array::from_fn(|at| blocks[at].flags[2] == 1);
        let seated = lockstep::original_lobby::file_players(&kinds, &free);
        assert_eq!(seated[0], Some(1), "the person plays player 1");
        // Its map shows each water tile's shoreline as the world's heights make it.
        let (chunk, version) = super::unpacked(&written, scenario::ChunkKind::Map).unwrap();
        let map = scenario::map::Map::parse_versioned(&chunk, version).unwrap();
        let (mut water, mut shore) = (0u32, 0u32);
        map.terrain(&mut |cell| {
            water += u32::from(cell.variant & 1);
            shore += u32::from(cell.variant > 1);
        });
        assert!(water >= shore, "shores are water tiles");
        assert_eq!(map.default_terrain, 2, "the default terrain");
        assert!(scenario::check::saved_game(&parsed).is_ok(), "the original's check passes");
        assert_eq!(unwritten, 0, "every unit is written");
        let living = |w: &game::world::World<'_>| -> Vec<(u32, u8)> {
            w.units().iter().filter(|u| u.alive).map(|u| (u.id, u.owner)).collect()
        };
        let (tick, before) = (world.tick(), living(&world));
        let mut resumed = crate::sim::Sim::load(&root, &written).unwrap();
        resumed.resume_saved_game(&written).unwrap();
        assert_eq!(resumed.saved_purchase(1), [1, 0], "the purchase's flags");
        let mut again = resumed.world().unwrap();
        assert_eq!(again.tick(), tick, "the clock where play left it");
        assert_ne!(world.computer_slots(), 0, "computer players");
        let after = living(&again);
        let missing: Vec<&(u32, u8)> = before.iter().filter(|u| !after.contains(u)).collect();
        assert!(
            missing.is_empty(),
            "{} of {} units lost: {missing:?}",
            missing.len(),
            before.len()
        );
        // The computer players are back.
        let seats = |w: &game::world::World<'_>| w.computer_slots() & !(1 << 1);
        assert_eq!(seats(&again), seats(&world), "the computer players' seats");
        // The world as the file has it, before the draws every load makes
        // (`World::keep_as_saved`), has the checksum of the one saved.
        let mut held = crate::sim::Sim::load(&root, &written).unwrap();
        held.resume_saved_game(&written).unwrap();
        held.keep_as_saved();
        let held = held.world().unwrap();
        let sums = [&world, &held].map(|w| w.original_checksum(OriginalCounters::default()));
        assert_eq!(sums[0], sums[1], "the checksum of the world saved");
        let queue = |w: &game::world::World<'_>, unit: u32| {
            let unit = w.unit(unit).unwrap();
            let goals = w.goals_queued(unit).iter().map(|goal| goal.target);
            core::iter::once(unit.goal.target).chain(goals).collect::<Vec<_>>()
        };
        if let Some(walker) = walker {
            assert!(queue(&held, walker) == queue(&world, walker), "every goal in its place");
            let own = crate::snapshot(&world, None);
            let (sum, whole) = (world.checksum(), queue(&world, walker));
            for _ in 0..20 {
                world.step();
            }
            assert_ne!(world.checksum(), sum, "played on");
            game::save::load_game(&mut world, None, &own).unwrap();
            assert_eq!(world.checksum(), sum, "the port's own save, back where it was");
            assert!(queue(&world, walker) == whole, "every goal of the port's own save");
            return;
        }
        // It plays on.
        let mut resumed_thinking = crate::sim::computers_for((&again, &data), 1 << 1, difficulty);
        for _ in 0..200 {
            resumed_thinking.step(&mut again);
            again.step();
        }
        assert_eq!(again.tick(), tick + 200, "played on");
    }

    /// Waterloo played five seconds and saved keeps its triggers' progress: the triggers read
    /// back from the file are switched, timed and queued as they were, with the same members
    /// and clock, and a recorded class change runs again on a world that lacks it.
    #[test]
    fn a_saved_game_keeps_its_triggers_progress() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let path = root.join(crate::triggers::WATERLOO);
        if !path.exists() || !root.join("game/data/db").exists() {
            eprintln!("no game data; skipping");
            return;
        }
        let path = path.to_str().unwrap();
        let file = std::fs::read(path).unwrap();
        let mut simulation = crate::sim::Sim::load(&root, &file).unwrap();
        let mut world = simulation.world().unwrap();
        let mut script = crate::triggers::Script::from_path(path).unwrap().unwrap();
        let mut running = script.start(1 << 1, 1).unwrap();
        for _ in 0..100 {
            world.step();
            running.triggers.step(&mut world, &mut |_| {});
        }
        let pages = [String::new(), String::new(), String::new()];
        let progress = Some((&running.triggers, &pages));
        let groups = crate::control_groups::Groups { player: 1, ..Default::default() };
        let names = crate::help_text::GivenNames::new();
        let said = crate::chat_history::History::new();
        let seated = crate::saved_players::Players { local: 1, ..Default::default() };
        let (written, _) =
            super::save_over(&world, progress, &file, ((&groups, &[]), &names, &said, &seated))
                .unwrap();
        let target = std::env::temp_dir().join("ee-triggers-progress.ees");
        std::fs::write(&target, &written).unwrap();
        let mut again = crate::triggers::Script::from_path(target.to_str().unwrap());
        std::fs::remove_file(&target).unwrap();
        let script = again.as_mut().unwrap().as_mut().unwrap();
        let mut back = script.start(1 << 1, 1).unwrap();
        let (then, now) = (&running.triggers, &back.triggers);
        assert_eq!(now.clock_ms().to_bits(), then.clock_ms().to_bits(), "the clock");
        assert_eq!(now.queued(), then.queued(), "the queue");
        for index in (0..).take_while(|i| then.trigger(*i).is_some()) {
            let (was, is) = (then.trigger(index).unwrap(), now.trigger(index).unwrap());
            assert_eq!((was.active, was.fired), (is.active, is.fired), "trigger {index}");
            assert_eq!(was.hold_start_ms, is.hold_start_ms, "trigger {index}");
        }
        for index in (0..).take_while(|i| then.object_record(*i).is_some()) {
            assert_eq!(then.object_members(index), now.object_members(index), "object {index}");
        }
        let copies = u32::try_from(then.extras().len()).unwrap();
        let mut fresh = simulation.world().unwrap();
        assert_eq!(back.reapply(&mut fresh).unwrap(), copies, "each copy run again");
        assert_eq!(back.reapply(&mut fresh).unwrap(), 0, "once");
    }
}
