//! Recording the game played and playing a recording back (`--record`, `--replay`), as
//! `crates/lockstep::replay` lays replays out: one turn per tick with the commands applied on
//! it, then the checksum the world and the computer players reached. A LAN game's ticks are the
//! host's, so it records what the network made this peer's game do instead
//! (`lockstep::replay_network`), logged as it happens ([`Log`]).
//!
//! A replay's setup is the hash of the world's snapshot at the start (`Session::start`), so a
//! replay plays back only on a world that starts byte for byte the same: the same scenario,
//! settings and player. A resumed saved game starts past tick 0: its turns count from the
//! tick it was resumed at (each turn names its first tick). The command line words that build
//! that start go into the file too, so `--replay FILE` alone plays it ([`arguments_with_start`]).
//!
//! Watching changes nothing in the recorded game: the keypad's speed keys change how fast it is
//! shown ([`Playback::set_pace`]), never the speed it was played at.

use game::command::Command;
use game::world::World;
use lockstep::original_feed::Feed;
use lockstep::replay::{self, Skipped};
use lockstep::replay_network::{self as network, Step};
use lockstep::{Players, wire};
use std::io::Write as _;
use std::time::Duration;

/// How often a recording is written out while the game runs, in ticks (five seconds).
const WRITE_EVERY_TICKS: u32 = 100;
/// The slowest and fastest a replay is shown, in percent of the recorded game's own time, and
/// the step between two presses of the speed keys.
const PACE_MIN: u32 = 25;
const PACE_MAX: u32 = 400;

/// The ticks a frame may run while a replay is sought, about two seconds of the game's at a
/// time: a minute is crossed in half a second of frames.
pub const SEEK_TICKS_PER_FRAME: u32 = 40;
const _: () = assert!(SEEK_TICKS_PER_FRAME > crate::sim::TICKS_PER_FRAME_MAX);
/// A thousandth of a millisecond at a hundredth of the pace: what a tick's time is counted in.
const PARTS_A_SECOND: u64 = 1_000_000 * 100;

/// What the game does with its ticks: nothing more, record them, or play recorded ones.
pub enum Tape {
    Off,
    Record(Recorder),
    Play(Box<Playback>),
}

impl std::fmt::Debug for Tape {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let name = match self {
            Tape::Off => "Off",
            Tape::Record(_) => "Record",
            Tape::Play(_) => "Play",
        };
        assert!(!name.is_empty(), "a name");
        assert!(name.len() <= 6, "a short name");
        f.write_str(name)
    }
}

/// The FNV-1a hash of `bytes`.
pub fn setup_of(bytes: &[u8]) -> u64 {
    let hash = bytes.iter().fold(0xcbf2_9ce4_8422_2325u64, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3)
    });
    assert!(bytes.is_empty() || hash != 0xcbf2_9ce4_8422_2325, "the bytes moved the hash");
    assert!(bytes.len() < usize::MAX, "a length");
    hash
}

/// A recording under way: the replay so far, and where it is written.
pub struct Recorder {
    path: String,
    bytes: Vec<u8>,
    /// Where the header, the settings and the start's words end and the turns begin.
    head: usize,
    turns: u32,
    /// The world's tick at the first turn recorded: 0, or a saved game's resumed tick.
    first_tick: Option<u32>,
    /// The game was saved since the last turn, which the next turn records
    /// (`game::command::Action::GameSaved`).
    saved: bool,
    /// The file, once made, and how many of `bytes` it holds: it only ever grows, so that what is
    /// written stays whatever ends the program.
    file: Option<std::fs::File>,
    written: usize,
}

impl Tape {
    /// The game is about to be saved: what the save changes in the world is made
    /// (`World::game_saved`) and recorded for the playback. A playback makes the recorded saves'
    /// changes, not those of a save made while watching.
    pub fn game_saved(&mut self, world: &mut World<'_>) {
        let tick = world.tick();
        match self {
            Tape::Play(_) => return,
            Tape::Record(recorder) => recorder.saved = true,
            Tape::Off => {}
        }
        world.game_saved();
        assert_eq!(world.tick(), tick, "a save moves no time");
        assert!(!matches!(self, Tape::Play(_)), "a game played");
    }

    /// Whether a recording plays: the person then watches and changes nothing.
    pub fn plays(&self) -> bool {
        matches!(self, Tape::Play(_))
    }

    /// Whether a recording plays that has ticks left to show.
    pub fn plays_on(&self) -> bool {
        let on = matches!(self, Tape::Play(playback) if !playback.ended());
        assert!(!on || self.plays(), "a playback");
        assert!(
            !on || !matches!(self, Tape::Play(p) if p.failed.is_some()),
            "none after a failure"
        );
        on
    }

    /// Whether the recording playing is of a game over the network.
    pub fn plays_network(&self) -> bool {
        let network = matches!(self, Tape::Play(playback) if playback.network);
        assert!(!network || self.plays(), "a playback");
        assert!(!network || !matches!(self, Tape::Play(p) if p.turns.is_empty()), "with ticks");
        network
    }

    /// The person skipped a cinematic or a message: recorded, since it changes the triggers.
    pub fn skipped(&mut self, skipped: Skipped) {
        assert!(!self.plays(), "a watcher skips nothing");
        if let Tape::Record(recorder) = self {
            let before = recorder.bytes.len();
            let mut record = [0u8; 2];
            replay::encode_skipped(skipped, &mut record);
            recorder.bytes.extend_from_slice(&record);
            assert_eq!(recorder.bytes.len(), before + 2, "recorded");
            // The peer's log goes on writing where the file ends ([`Log::sink`]).
            if recorder.file.is_some()
                && let Err(error) = recorder.write()
            {
                eprintln!("recording: {error}");
            }
        }
    }

    /// The world is back at its start (Restart Game): a recording starts over, since what it
    /// held was of the game given up, and a playback shows its first tick next.
    pub fn restarted(&mut self) {
        match self {
            Tape::Off => {}
            Tape::Record(recorder) => recorder.restart(),
            Tape::Play(playback) => playback.rewind(),
        }
        assert!(!matches!(self, Tape::Record(r) if r.turns > 0), "nothing recorded yet");
        assert!(!matches!(self, Tape::Play(p) if p.next > 0), "nothing played yet");
    }

    /// Another game's state was loaded over the one recorded, whose recording ends there: it is
    /// written out, and nothing more is. Returns whether there was one.
    pub fn loaded_over(&mut self) -> bool {
        assert!(!self.plays(), "nothing loads over a replay");
        let recorded = matches!(self, Tape::Record(_));
        *self = Tape::Off;
        assert!(!self.plays(), "a game played");
        recorded
    }

    /// Shift with the keypad's + or − while watching: the recording shown `ticks` on or back
    /// from where it stands, within it. The turn it goes to, and whether the world must first go
    /// back to its start; none when nothing plays or it has stopped at a difference.
    pub fn seek_by(&mut self, ticks: i64) -> Option<(usize, bool)> {
        let Tape::Play(playback) = self else { return None };
        if playback.failed.is_some() {
            return None;
        }
        let here = i64::try_from(playback.next).unwrap_or(i64::MAX);
        let target = usize::try_from(here.saturating_add(ticks).max(0)).unwrap_or(0);
        let back = playback.seek_to(target);
        let target = target.min(playback.turns.len());
        assert!(back == (target < playback.next), "back only before here");
        assert!(target <= playback.turns.len(), "within the recording");
        Some((target, back))
    }

    /// The most ticks a frame runs: more while a replay is sought.
    pub fn frame_ticks_max(&self) -> u32 {
        let seeking = matches!(self, Tape::Play(playback) if playback.seeking());
        let most = if seeking { SEEK_TICKS_PER_FRAME } else { crate::sim::TICKS_PER_FRAME_MAX };
        assert!(most >= crate::sim::TICKS_PER_FRAME_MAX, "never fewer than a game runs");
        most
    }

    /// The keypad's speed key while watching: the next pace the recording is shown at, in
    /// percent; none when nothing plays.
    pub fn watch_faster(&mut self, faster: bool) -> Option<u32> {
        let Tape::Play(playback) = self else { return None };
        let before = playback.pace;
        let pace = if faster { before.saturating_mul(2) } else { before / 2 };
        playback.set_pace(pace);
        assert!(playback.pace == before || (playback.pace > before) == faster, "the asked way");
        assert!((PACE_MIN..=PACE_MAX).contains(&playback.pace), "within the range");
        Some(playback.pace)
    }
}

/// `text` in a record of at most the replay's limit, cut at the limit.
fn settings_record(text: &str) -> Vec<u8> {
    let text = &text.as_bytes()[..text.len().min(replay::SETTINGS_BYTES_MAX as usize)];
    let mut record = vec![0u8; 5 + text.len()];
    let written = replay::encode_settings(text, &mut record).expect("cut to the limit");
    assert_eq!(written as usize, record.len(), "the whole record");
    assert!(record.len() >= 5, "the framing");
    record
}

impl Recorder {
    /// A recording of the game whose world started as `start` (a saved-game snapshot), what it
    /// started from described by `settings` (cut to the replay's limit), and `arguments` the
    /// command line words that build it (left out when too long or holding a line's end).
    pub fn new(
        path: String,
        start: &[u8],
        players: u8,
        (settings, arguments): (&str, &[String]),
    ) -> Recorder {
        let mut bytes = vec![0u8; replay::HEADER_BYTES as usize];
        let header = replay::Header { seed: 1, players, setup: setup_of(start) };
        replay::encode_header(&header, &mut bytes);
        bytes.extend_from_slice(&settings_record(settings));
        let whole = !arguments.is_empty() && arguments.iter().all(|a| !a.contains('\n'));
        let words = arguments.join("\n");
        let mut record = vec![0u8; 5 + words.len()];
        if whole && replay::encode_arguments(words.as_bytes(), &mut record).is_some() {
            bytes.extend_from_slice(&record);
        }
        assert_eq!(bytes[..4], replay::MAGIC, "a replay");
        assert!(!start.is_empty(), "a world to start from");
        assert!(players >= 1, "a game has players");
        assert!(!path.is_empty(), "a place to write");
        let head = bytes.len();
        let (file, written) = (None, 0);
        Recorder { path, bytes, head, turns: 0, first_tick: None, saved: false, file, written }
    }

    /// Forgets every turn: the game starts again.
    fn restart(&mut self) {
        assert!(self.bytes.len() >= self.head, "the head is kept");
        self.bytes.truncate(self.head);
        (self.turns, self.first_tick, self.saved) = (0, None, false);
        (self.file, self.written) = (None, 0); // Made anew at the next write.
        assert_eq!(self.bytes[..4], replay::MAGIC, "a replay");
    }

    /// Records the turn about to run: the commands the world will apply on its next tick.
    pub fn turn(&mut self, world: &World<'_>) -> Result<(), String> {
        let tick = world.tick();
        let first = *self.first_tick.get_or_insert(tick);
        // A save comes before the tick's commands: the world's own player's, ahead of theirs.
        let saved = std::mem::take(&mut self.saved).then_some(Command {
            tick,
            player: 0,
            sequence: 0,
            action: game::command::Action::GameSaved,
        });
        let waiting = world.pending_commands().iter().filter(|c| c.tick == tick).copied();
        let commands: Vec<Command> = saved.into_iter().chain(waiting).collect();
        let turn = wire::Turn { turn: self.turns, first_tick: tick, ticks: 1 };
        let mut message = vec![0u8; 16 + commands.len() * (6 + wire::ACTION_BYTES_MAX as usize)];
        let length =
            wire::encode_turn(&turn, &commands, &mut message).ok_or("a turn too large")? as usize;
        let mut record = vec![0u8; length + 5];
        replay::encode_turn(&message[..length], &mut record).ok_or("a turn too large")?;
        let before = self.bytes.len();
        self.bytes.extend_from_slice(&record);
        assert!(length > 0, "a turn has a header");
        assert!(length <= message.len(), "encoded inside its buffer");
        assert_eq!(self.bytes.len(), before + length + 5, "the turn and its framing");
        assert!(commands.iter().all(|c| c.tick == tick), "this tick's commands");
        assert_eq!(self.turns, tick - first, "a turn a tick from the start");
        Ok(())
    }

    /// Records the checksum the turn just run reached, and writes the recording out now and
    /// then.
    pub fn agreed(&mut self, checksum: u64) -> Result<(), String> {
        let mut record = [0u8; 13];
        let written = replay::encode_agreed(self.turns, checksum, &mut record);
        assert_eq!(written, 13, "a whole record");
        assert_eq!(record[5..], checksum.to_le_bytes(), "the checksum stored");
        self.bytes.extend_from_slice(&record);
        self.turns += 1;
        if self.turns % WRITE_EVERY_TICKS == 0 {
            self.write()?;
        }
        assert!(self.turns > 0, "a turn was recorded");
        Ok(())
    }

    /// What a peer of a game over the network logged since the last time, which left the world
    /// at `tick`. The log writes to the file itself from then on, each thing before the game does
    /// it, so that a program that stops in the middle of a tick has recorded that tick's orders.
    pub fn network(&mut self, log: &mut Log, tick: u32) -> Result<(), String> {
        let before = self.turns;
        assert!(log.ticks >= before, "one peer's log");
        self.bytes.append(&mut log.bytes);
        assert!(log.bytes.is_empty(), "taken once");
        if log.sink.is_some() {
            self.written = self.bytes.len();
        }
        self.turns = log.ticks;
        self.first_tick.get_or_insert(tick - (log.ticks - before));
        assert!(self.turns >= before, "ticks only add up");
        assert_eq!(self.first_tick() + self.turns, tick, "every tick recorded");
        if let Some(error) = log.failed.take() {
            return Err(format!("{}: {error}", self.path));
        }
        if log.sink.is_none() {
            self.write()?;
            log.sink = self.file.as_ref().and_then(|file| file.try_clone().ok());
        }
        Ok(())
    }

    /// The world's tick when recording began.
    pub fn first_tick(&self) -> u32 {
        let first = self.first_tick.unwrap_or(0);
        assert!(self.first_tick.is_some() || self.turns == 0, "set by the first turn");
        assert!(first.checked_add(self.turns).is_some(), "ticks that fit");
        first
    }

    /// The turns recorded so far.
    pub fn turns(&self) -> u32 {
        assert!(self.bytes.len() >= replay::HEADER_BYTES as usize, "a header at least");
        assert!(self.turns < u32::MAX, "a count");
        self.turns
    }

    /// Writes what the file does not hold yet.
    pub fn write(&mut self) -> Result<(), String> {
        let failed = |e: std::io::Error| format!("{}: {e}", self.path);
        if self.file.is_none() {
            self.file = Some(std::fs::File::create(&self.path).map_err(failed)?);
            self.written = 0;
        }
        let file = self.file.as_mut().expect("just made");
        file.write_all(&self.bytes[self.written..]).map_err(failed)?;
        self.written = self.bytes.len();
        assert!(self.bytes.len() >= replay::HEADER_BYTES as usize, "a header at least");
        assert!(!self.path.is_empty(), "a place to write");
        assert_eq!(self.bytes[..4], replay::MAGIC, "a replay");
        Ok(())
    }
}

/// A recording is written out when the game ends, however it ends.
impl Drop for Recorder {
    fn drop(&mut self) {
        if let Err(error) = self.write() {
            eprintln!("recording: {error}");
        }
        assert!(!self.path.is_empty(), "a place it was written");
        assert!(self.bytes.len() >= replay::HEADER_BYTES as usize, "a header at least");
    }
}

/// The physics ticks of a game over the network from one recorded checksum to the next. The
/// checksum folds the whole world, every tile's visibility for every player among it, some 20 ms
/// on a huge map: worked out each tick it took nine tenths of a ten-seat game's time and the
/// picture fell to 2 frames a second (2026-12-23).
pub const TICKS_A_CHECKSUM: u32 = 200;

/// What a peer of a game over the network did since the recording last took it, in records.
#[derive(Debug, Default)]
pub struct Log {
    bytes: Vec<u8>,
    /// The recording's file, which each record goes to as it is logged; none before the recorder
    /// first takes the log, and after a write that failed.
    sink: Option<std::fs::File>,
    failed: Option<String>,
    /// The physics ticks logged since the game began.
    ticks: u32,
}

impl Log {
    /// Keeps `record` for the recorder and writes it out.
    fn keep(&mut self, record: &[u8]) {
        assert!(!record.is_empty(), "something to keep");
        self.bytes.extend_from_slice(record);
        if let Some(Err(error)) = self.sink.as_mut().map(|file| file.write_all(record)) {
            (self.sink, self.failed) = (None, Some(error.to_string()));
        }
        assert!(self.failed.is_none() || self.sink.is_none(), "nothing more after a failure");
    }

    /// The network made the game do `step`.
    pub fn step(&mut self, step: &Step<'_>) {
        let before = self.bytes.len();
        let mut record = [0u8; 5 + network::STEP_BYTES_MAX as usize];
        let length = replay::encode_network(step, &mut record).expect("a tick's inputs at most");
        self.keep(&record[..length as usize]);
        assert!(self.bytes.len() > before, "logged");
        assert!(!matches!(step, Step::Tick), "a tick comes with its checksum");
    }

    /// Whether the next physics tick logged keeps its checksum: one in [`TICKS_A_CHECKSUM`].
    pub fn sums_next(&self) -> bool {
        const { assert!(TICKS_A_CHECKSUM > 0, "some tick") };
        let sums = self.ticks % TICKS_A_CHECKSUM == 0;
        assert!(sums || self.ticks > 0, "the first tick has one");
        sums
    }

    /// A physics tick ran, after which the world and its players sum to `checksum`, where it was
    /// worked out ([`Log::sums_next`]).
    pub fn tick(&mut self, checksum: Option<u64>) {
        let mut record = [0u8; 16];
        let length = replay::encode_network(&Step::Tick, &mut record).expect("a byte");
        self.keep(&record[..length as usize]);
        if let Some(checksum) = checksum {
            let mut agreed = [0u8; 13];
            replay::encode_agreed(self.ticks, checksum, &mut agreed);
            self.keep(&agreed);
        }
        self.ticks += 1;
        assert_eq!(length, 6, "the framing and a byte");
        assert!(self.ticks > 0, "a tick logged");
    }
}

/// What a recorded tick runs.
#[derive(Debug)]
enum Run {
    /// A turn of one tick and its commands ([`wire`]).
    Turn(Vec<u8>),
    /// A physics tick of a game over the network.
    Physics,
}

/// What happened between two recorded ticks.
#[derive(Debug)]
enum Between {
    Skipped(Skipped),
    Network(Vec<u8>),
}

/// A recorded tick: what came before it, the tick, and the checksum it reached.
#[derive(Debug)]
struct Recorded {
    before: Vec<Between>,
    run: Run,
    checksum: Option<u64>,
}

/// A recording being played back: its turns and checksums, and how far it has gone.
pub struct Playback {
    turns: Vec<Recorded>,
    next: usize,
    client: lockstep::Client,
    /// Runs a network game's steps again (boxed: its selections hold 1.8 MiB).
    feed: Box<Feed>,
    /// Whether the recording is of a game over the network.
    network: bool,
    /// Where and why playback stopped before the recording's end, if it did.
    pub failed: Option<String>,
    reported: bool,
    /// The world's tick at the first turn played: the recording's first turn's tick.
    first_tick: Option<u32>,
    /// What the recorded game started from, when the replay says (version 4 on).
    pub settings: Option<String>,
    /// How fast it is shown, in percent of the game's own time.
    pace: u32,
    /// The time played when it last ran, and what of it no tick has used yet, in
    /// [`PARTS_A_SECOND`]ths of a tick.
    clock: Option<Duration>,
    owed: u64,
    /// The messages the recorded person skipped, for the screen to skip too.
    messages_skipped: u32,
    /// The turn a seek runs to, as fast as frames allow, before the pace counts again.
    seek: Option<usize>,
}

/// A replay's bytes read whole into its ticks and its settings.
fn read_turns(bytes: &[u8]) -> Result<(Vec<Recorded>, Option<String>), String> {
    let parsed = replay::Replay::parse(bytes).map_err(|e| format!("{e:?}"))?;
    let mut turns: Vec<Recorded> = Vec::new();
    let (mut before, mut settings) = (Vec::new(), None);
    for record in parsed.records() {
        let at = turns.len();
        match record.map_err(|e| format!("{e:?}"))? {
            replay::Record::Turn(message) => {
                let (turn, _) =
                    wire::decode_turn(message).map_err(|e| format!("turn {at}: {e:?}"))?;
                if turn.ticks != 1 || turn.turn as usize != at {
                    return Err(format!("turn {at} is not one tick of a game the app recorded"));
                }
                let run = Run::Turn(message.to_vec());
                turns.push(Recorded { before: std::mem::take(&mut before), run, checksum: None });
            }
            replay::Record::Agreed { turn, checksum } => {
                let last = turns.last_mut().ok_or("a checksum first")?;
                if turn as usize + 1 != at || last.checksum.is_some() || !before.is_empty() {
                    return Err(format!("the checksum of turn {turn} after turn {at}"));
                }
                last.checksum = Some(checksum);
            }
            replay::Record::Settings(text) => {
                settings = Some(String::from_utf8_lossy(text).into_owned());
            }
            replay::Record::Skipped(skipped) => before.push(Between::Skipped(skipped)),
            replay::Record::Network(step) => match network::decode(step) {
                None => return Err(format!("a damaged step before turn {at}")),
                Some(Step::Tick) => {
                    let before = std::mem::take(&mut before);
                    turns.push(Recorded { before, run: Run::Physics, checksum: None });
                }
                Some(_) => before.push(Between::Network(step.to_vec())),
            },
            replay::Record::Arguments(_) => {}
        }
    }
    assert!(turns.len() <= bytes.len(), "every turn takes bytes");
    assert!(before.len() <= bytes.len(), "and everything between them");
    Ok((turns, settings))
}

impl Playback {
    /// Reads the replay at `path`, which must have been recorded from a world that started as
    /// `start`. A file damaged anywhere is refused whole.
    pub fn load(path: &str, start: &[u8]) -> Result<Playback, String> {
        let bytes = std::fs::read(path).map_err(|e| format!("{path}: {e}"))?;
        let parsed = replay::Replay::parse(&bytes).map_err(|e| format!("{path}: {e:?}"))?;
        if parsed.header.setup != setup_of(start) {
            return Err(format!("{path} was recorded from another start (scenario or player)"));
        }
        let (turns, settings) = read_turns(&bytes).map_err(|e| format!("{path}: {e}"))?;
        assert!(!start.is_empty(), "a world to start from");
        assert_eq!(parsed.header.setup, setup_of(start), "its own start");
        Ok(Playback {
            network: turns.iter().any(|t| matches!(t.run, Run::Physics)),
            turns,
            next: 0,
            client: lockstep::Client::new(0),
            feed: Box::default(),
            failed: None,
            reported: false,
            first_tick: None,
            settings,
            pace: 100,
            clock: None,
            owed: 0,
            messages_skipped: 0,
            seek: None,
        })
    }

    /// The premade civilizations a network game's requests are checked against.
    pub fn set_premades(&mut self, premades: game::civilization_request::PremadeTable) {
        self.feed.premades = premades;
        assert_eq!(self.feed.premades.len(), premades.len(), "kept");
        assert_eq!(self.next, 0, "before its first tick");
    }

    /// Shows the recording at `percent` of the game's own time, within the range kept.
    pub fn set_pace(&mut self, percent: u32) {
        self.pace = percent.clamp(PACE_MIN, PACE_MAX);
        assert!((PACE_MIN..=PACE_MAX).contains(&self.pace), "within the range");
        assert!(self.pace > 0, "it goes on");
    }

    /// The world is back at the recording's start, so its first turn is next. The pace stays,
    /// and a seek back is then run.
    fn rewind(&mut self) {
        let seek = self.seek.take();
        let premades = self.feed.premades;
        *self.feed = Feed::default();
        self.feed.premades = premades;
        self.client = lockstep::Client::new(0);
        (self.next, self.first_tick, self.failed) = (0, None, None);
        (self.reported, self.messages_skipped) = (false, 0);
        (self.clock, self.owed, self.seek) = (None, 0, seek.filter(|t| *t > 0));
        assert!(self.next == 0 && self.failed.is_none(), "as loaded");
        assert!(self.ended() == self.turns.is_empty(), "the whole recording is left");
        assert!((PACE_MIN..=PACE_MAX).contains(&self.pace), "the pace stays");
    }

    /// Whether nothing is left to show: the recording's end, or where it stopped.
    pub fn ended(&self) -> bool {
        let ended = self.failed.is_some() || self.next >= self.turns.len();
        assert!(self.next <= self.turns.len(), "within the recording");
        assert!(ended || self.failed.is_none(), "a failure ends it");
        ended
    }

    /// The tick the world, now at `tick` and running `rate` ticks a second, should have reached
    /// once `elapsed` has been played, at the pace asked for. Counted from call to call, as the
    /// pace may change, and over the network the rate; the first counts from the world's own
    /// time.
    pub fn due(&mut self, tick: u32, (elapsed, rate): (Duration, u32)) -> u32 {
        assert!(rate > 0, "a rate");
        // A seek runs whatever the clock says, the pause too, and owes nothing after it.
        if let Some(target) = self.seek {
            (self.clock, self.owed) = (Some(elapsed), 0);
            let left = u32::try_from(target.saturating_sub(self.next)).unwrap_or(u32::MAX);
            return tick.saturating_add(left);
        }
        let own = Duration::from_micros((u64::from(tick) * 1_000_000).div_ceil(u64::from(rate)));
        let before = self.clock.filter(|before| *before <= elapsed).unwrap_or(own.min(elapsed));
        self.clock = Some(elapsed);
        // Paused: nothing runs, not even what is owed.
        if elapsed == before {
            return tick;
        }
        let passed = u64::try_from((elapsed - before).as_micros()).unwrap_or(u64::MAX);
        let parts = passed.saturating_mul(u64::from(rate)).saturating_mul(u64::from(self.pace));
        self.owed = self.owed.saturating_add(parts);
        let whole = u32::try_from(self.owed / PARTS_A_SECOND).unwrap_or(u32::MAX);
        assert!(self.clock == Some(elapsed), "counted");
        tick.saturating_add(whole)
    }

    /// Runs the next recorded tick: what came before it and its commands, the world's step with
    /// `players` (the computer players and the triggers) inside it, then the checksum check.
    /// False when the recording has ended or has failed.
    pub fn step(&mut self, world: &mut World<'_>, players: &mut dyn Players) -> bool {
        if self.ended() {
            return false;
        }
        let tick = world.tick();
        let first = *self.first_tick.get_or_insert(tick);
        self.owed = self.owed.saturating_sub(PARTS_A_SECOND);
        let ran = if tick.checked_sub(first).map(|t| t as usize) == Some(self.next) {
            self.run(world, players)
        } else {
            Err("the world is not where the recording was".to_owned())
        };
        let reached = world.tick();
        let wrong = match ran {
            Err(error) => Some(error),
            Ok(None) => None,
            Ok(Some(recorded)) => {
                let played = players.checksum(world);
                (played != recorded).then(|| {
                    format!("the checksum differs ({recorded:016x} recorded, {played:016x} played)")
                })
            }
        };
        // A tick counts as played once it ran, whatever it reached.
        self.next += usize::from(reached == tick + 1);
        if self.seek.is_some_and(|target| self.next >= target) {
            self.seek = None;
        }
        if let Some(wrong) = wrong {
            self.failed = Some(format!("tick {reached}: {wrong}"));
        }
        assert!(self.next <= self.turns.len(), "within the recording");
        assert!(self.failed.is_some() || reached == tick + 1, "a turn a tick");
        self.failed.is_none()
    }

    /// The next recorded tick on `world`, unchecked: the checksum it should have reached.
    fn run(
        &mut self,
        world: &mut World<'_>,
        players: &mut dyn Players,
    ) -> Result<Option<u64>, String> {
        let tick = world.tick();
        let Recorded { before, run, checksum } = &self.turns[self.next];
        for between in before {
            match between {
                Between::Skipped(skipped) => {
                    players.skip(world, *skipped);
                    self.messages_skipped += u32::from(*skipped == Skipped::Message);
                }
                Between::Network(bytes) => {
                    let step = network::decode(bytes).expect("read as it was loaded");
                    network::apply(&step, &mut self.feed, (&mut *world, &mut *players))
                        .ok_or_else(|| format!("{step:?} cannot happen here"))?;
                }
            }
        }
        match run {
            Run::Turn(message) => {
                self.client.apply(message, world, players).map_err(|e| format!("{e:?}"))?;
            }
            Run::Physics => {
                network::apply(&Step::Tick, &mut self.feed, (&mut *world, &mut *players))
                    .ok_or("a tick before the game began")?;
            }
        }
        assert_eq!(world.tick(), tick + 1, "the turn ran one tick");
        assert!(self.next < self.turns.len(), "a turn of the recording");
        Ok(*checksum)
    }

    /// The messages the recorded person skipped since the last time, for the screen.
    pub fn take_messages_skipped(&mut self) -> u32 {
        let skipped = std::mem::take(&mut self.messages_skipped);
        assert_eq!(self.messages_skipped, 0, "taken");
        assert!(skipped as usize <= 1 << 24, "a person's presses");
        skipped
    }

    /// Once, when the playback has ended or failed: what happened, for the person.
    pub fn report(&mut self) -> Option<String> {
        if !self.ended() || self.reported {
            return None;
        }
        self.reported = true;
        let (played, recorded) = self.progress();
        let of = self.settings.as_deref().map_or(String::new(), |s| format!(" of {s}"));
        let outcome = match &self.failed {
            Some(failure) => format!("replay{of} stopped at {failure}"),
            None => {
                format!("replay{of} played {played} of {recorded} ticks, every checksum agreed")
            }
        };
        assert!(self.reported, "reported once");
        assert!(played <= recorded, "within the recording");
        assert!(self.failed.is_some() || played == recorded, "an unfailed replay ends at its end");
        assert!(!outcome.is_empty(), "something to say");
        Some(outcome)
    }

    /// The world's tick when playback began.
    pub fn first_tick(&self) -> u32 {
        let first = self.first_tick.unwrap_or(0);
        assert!(self.first_tick.is_some() || self.next == 0, "set by the first turn");
        assert!(self.next <= self.turns.len(), "within the recording");
        first
    }

    /// Shows the recording from its turn `target` (within it) as soon as frames can run there:
    /// on from here, or, before here, once the world is back at its start
    /// ([`Tape::restarted`]). Whether the world must go back first.
    pub fn seek_to(&mut self, target: usize) -> bool {
        let target = target.min(self.turns.len());
        let back = target < self.next;
        self.seek = (target > self.next || back).then_some(target);
        assert!(self.seek.is_none_or(|t| t <= self.turns.len()), "within the recording");
        assert!(!back || self.seek == Some(target), "kept for after the restart");
        back
    }

    /// Whether a seek is running.
    pub fn seeking(&self) -> bool {
        let seeking = self.seek.is_some();
        assert!(!seeking || !self.turns.is_empty(), "a recording to seek in");
        seeking
    }

    /// The turns played and the turns recorded.
    pub fn progress(&self) -> (usize, usize) {
        assert!(self.next <= self.turns.len(), "within the recording");
        assert!(self.turns.len() < usize::MAX, "a counted recording");
        (self.next, self.turns.len())
    }
}

/// The words that name a game to build, any of which says what a replay is to be played on.
const GAMES: [&str; 5] = ["--scenario", "--saved-game", "--random-map", "--edit", "--lan"];

/// `arguments` with the recorded game's own start before them when they ask for a replay and
/// name no game: the file's words (version 7 on). A replay without them, or one that does not
/// read, is an error that says so.
pub fn arguments_with_start(arguments: &[String]) -> Result<Vec<String>, String> {
    let asked = arguments.iter().position(|a| a == "--replay");
    let named = arguments.iter().any(|a| GAMES.contains(&a.as_str()));
    let Some(path) = asked.and_then(|at| arguments.get(at + 1)).filter(|_| !named) else {
        return Ok(arguments.to_vec());
    };
    let bytes = std::fs::read(path).map_err(|e| format!("{path}: {e}"))?;
    let parsed = replay::Replay::parse(&bytes).map_err(|e| format!("{path}: {e:?}"))?;
    let words = parsed.records().find_map(|record| match record {
        Ok(replay::Record::Arguments(words)) => Some(String::from_utf8_lossy(words).into_owned()),
        _ => None,
    });
    let Some(words) = words else {
        return Err(format!("{path} does not say what game it is of: name it as it was started"));
    };
    let mut all: Vec<String> = words.split('\n').map(str::to_owned).collect();
    // Only the words that build a game are the file's to say (`Options::start_arguments`).
    if let Some(other) = all.iter().step_by(2).find(|w| !START_WORDS.contains(&w.as_str())) {
        return Err(format!("{path}: {other} does not start a game"));
    }
    all.extend_from_slice(arguments);
    assert!(all.len() > arguments.len(), "the game named");
    assert!(all.ends_with(arguments), "what was asked is kept");
    Ok(all)
}

/// The words a recording may start its game with, each followed by its value.
pub const START_WORDS: [&str; 9] = [
    "--scenario",
    "--saved-game",
    "--random-map",
    "--resume",
    "--player",
    "--lobby-checks",
    "--difficulty",
    "--lan-seed",
    "--lan-people",
];

#[cfg(test)]
mod tests {
    use super::{Playback, Recorder, Tape, WRITE_EVERY_TICKS, setup_of};
    use lockstep::{replay, wire};

    /// A path for a test's recording, unique to the process and the test.
    fn path(name: &str) -> String {
        let file = format!("tape-test-{}-{name}.eerp", std::process::id());
        std::env::temp_dir().join(file).to_str().unwrap().to_owned()
    }

    /// A replay opens and a network game's feed is made on the main thread, whose stack is 8 MB
    /// (macOS, and Windows by the linker flag). A feed holds every player's selection and saved
    /// groups, 1.8 MiB since they take whole armies, so both are made here on half of that (an
    /// explicit size, which `RUST_MIN_STACK` does not raise), the copies a dev build leaves too.
    #[test]
    fn a_replay_opens_on_half_the_main_threads_stack() {
        let file = path("stack");
        Recorder::new(file.clone(), b"the start", 2, ("map=Waterloo", &[])).write().unwrap();
        let opened = file.clone();
        let opening = std::thread::Builder::new().stack_size(4 << 20).spawn(move || {
            let playback = Playback::load(&opened, b"the start").unwrap();
            let feed: Box<super::Feed> = Box::default();
            assert_eq!(feed.messages, playback.feed.messages, "both before their first tick");
            assert!(playback.ended(), "nothing recorded");
        });
        opening.unwrap().join().expect("both fit");
        std::fs::remove_file(&file).unwrap();
    }

    /// The setup hash is FNV-1a over the world's snapshot: the published 64-bit test vectors
    /// for the empty input, "a" and "foobar", and a flipped byte moves it.
    #[test]
    fn the_setup_hash_is_fnv_1a() {
        assert_eq!(setup_of(b""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(setup_of(b"a"), 0xaf63_dc4c_8601_ec8c);
        assert_eq!(setup_of(b"foobar"), 0x8594_4171_f739_67e8);
        assert_ne!(setup_of(b"foobaR"), setup_of(b"foobar"));
    }

    /// A recording with no turns is a replay that reads back: the header carries the start's
    /// hash and the players, the settings come back as written, and playing it back ends at
    /// once, reporting once.
    #[test]
    fn an_empty_recording_reads_back() {
        let file = path("empty");
        let mut recorder = Recorder::new(file.clone(), b"the start", 3, ("map=Waterloo", &[]));
        assert_eq!((recorder.turns(), recorder.first_tick()), (0, 0));
        recorder.write().unwrap();
        let bytes = std::fs::read(&file).unwrap();
        assert_eq!(bytes[..4], replay::MAGIC);
        let parsed = replay::Replay::parse(&bytes).unwrap();
        assert_eq!((parsed.header.players, parsed.header.setup), (3, setup_of(b"the start")));
        let mut playback = Playback::load(&file, b"the start").unwrap();
        assert_eq!(playback.settings.as_deref(), Some("map=Waterloo"));
        assert_eq!(playback.progress(), (0, 0));
        assert_eq!(playback.first_tick(), 0);
        let said = playback.report().unwrap();
        assert_eq!(said, "replay of map=Waterloo played 0 of 0 ticks, every checksum agreed");
        assert_eq!(playback.report(), None, "once");
        drop(recorder);
        std::fs::remove_file(&file).unwrap();
    }

    /// A replay plays back only on the world it was recorded from, and a file that is
    /// missing, not a replay, or starts with a checksum is refused with its path.
    #[test]
    fn a_replay_that_does_not_fit_is_refused() {
        let file = path("refused");
        let mut recorder = Recorder::new(file.clone(), b"one start", 2, ("", &[]));
        recorder.agreed(5).unwrap();
        assert_eq!(recorder.turns(), 1, "a checksum counts its turn");
        recorder.write().unwrap();
        let other = Playback::load(&file, b"another start").err().unwrap();
        assert!(other.contains("another start") && other.contains(&file), "{other}");
        let first = Playback::load(&file, b"one start").err().unwrap();
        assert!(first.contains("a checksum first"), "{first}");
        assert!(Playback::load(&path("missing"), b"x").is_err());
        std::fs::write(&file, b"garbage").unwrap();
        assert!(Playback::load(&file, b"one start").err().unwrap().contains(&file));
        drop(recorder);
        std::fs::remove_file(&file).unwrap();
    }

    /// A network game's recording is on the disk as the game goes: a tick's orders before the tick
    /// runs, though nobody ever closes the recording, and a skipped message in its place.
    #[test]
    fn a_network_game_is_written_before_it_is_played() {
        use lockstep::replay_network::Step;
        let file = path("network");
        let mut recorder = Recorder::new(file.clone(), b"the start", 2, ("", &[]));
        let mut log = super::Log::default();
        log.step(&Step::Begin { own: 1, loaded: 0, people: 6 });
        recorder.network(&mut log, 0).unwrap();
        log.step(&Step::Open { rate: 20, count: 0, inputs: &[] });
        log.tick(Some(7));
        recorder.network(&mut log, 1).unwrap();
        let mut tape = Tape::Record(recorder);
        tape.skipped(super::Skipped::Message);
        let orders = [9u8; 40];
        log.step(&Step::Open { rate: 20, count: 1, inputs: &orders });
        let bytes = std::fs::read(&file).unwrap();
        assert!(bytes.ends_with(&orders), "the orders of a tick that has not run");
        let replay = replay::Replay::parse(&bytes).unwrap();
        let kinds: Vec<String> = replay
            .records()
            .map(|record| format!("{:?}", record.unwrap()))
            .map(|told| told.split(['(', ' ', '{']).next().unwrap().to_owned())
            .collect();
        let after = ["Network", "Network", "Network", "Agreed", "Skipped", "Network"];
        assert!(kinds.ends_with(&after.map(str::to_owned)), "in order: {kinds:?}");
        std::mem::forget(tape);
        std::fs::remove_file(&file).unwrap();
    }

    /// A turn followed by its checksum reads back as one recorded turn; the recording is
    /// written out by itself every `WRITE_EVERY_TICKS` checksums, not before.
    #[test]
    fn a_recording_writes_itself_out_now_and_then() {
        let file = path("often");
        let mut recorder = Recorder::new(file.clone(), b"s", 1, ("", &[]));
        let mut turn = [0u8; 48];
        let mut message = [0u8; 32];
        let one = wire::Turn { turn: 0, first_tick: 0, ticks: 1 };
        let written = wire::encode_turn(&one, &[], &mut message).unwrap() as usize;
        let length = replay::encode_turn(&message[..written], &mut turn).unwrap();
        recorder.bytes.extend_from_slice(&turn[..length as usize]);
        recorder.agreed(77).unwrap();
        recorder.write().unwrap();
        let playback = Playback::load(&file, b"s").unwrap();
        assert_eq!(playback.progress(), (0, 1), "one turn recorded, none played");
        let written = || std::fs::metadata(&file).unwrap().len();
        let before = written();
        for _ in 1..WRITE_EVERY_TICKS - 1 {
            recorder.agreed(1).unwrap();
        }
        assert_eq!(written(), before, "not yet");
        recorder.agreed(1).unwrap();
        assert!(written() > before, "at {WRITE_EVERY_TICKS} turns");
        assert_eq!(recorder.turns(), WRITE_EVERY_TICKS);
        drop(recorder);
        std::fs::remove_file(&file).unwrap();
    }

    /// A save made while recording goes into the next turn alone, ahead of the tick's commands,
    /// and comes back from the recording as the world's own `GameSaved`; so does a resignation,
    /// a command of no fields too.
    #[test]
    fn a_save_is_recorded_once() {
        use game::command::{Action, Command};
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let scenario = root.join(crate::triggers::WATERLOO);
        if !scenario.exists() {
            eprintln!("no game data; skipping");
            return;
        }
        let (sim, _, _) =
            crate::sim::Sim::for_scenario(&root, Some(scenario.to_str().unwrap())).unwrap();
        let mut sim = sim.unwrap();
        let mut world = sim.world().unwrap();
        let file = path("saved");
        let mut tape =
            Tape::Record(Recorder::new(file.clone(), b"s", world.player_count(), ("", &[])));
        tape.game_saved(&mut world);
        let concede =
            Command { tick: world.tick(), player: 1, sequence: 0, action: Action::Concede };
        world.submit(concede).unwrap();
        let Tape::Record(recorder) = &mut tape else { unreachable!("recording") };
        for _ in 0..2 {
            recorder.turn(&world).unwrap();
            world.step();
            recorder.agreed(0).unwrap();
        }
        recorder.write().unwrap();
        let playback = Playback::load(&file, b"s").unwrap();
        let commands = |turn: usize| {
            let super::Run::Turn(message) = &playback.turns[turn].run else { panic!("a turn") };
            let (_, commands) = wire::decode_turn(message).unwrap();
            commands.map(|c| c.action).collect::<Vec<_>>()
        };
        assert_eq!(commands(0), [Action::GameSaved, Action::Concede], "the save first");
        assert!(commands(1).is_empty(), "once");
        drop(tape);
        std::fs::remove_file(&file).unwrap();
    }

    /// A saved game loaded over the game recorded ends the recording there, written out; what
    /// the person skips is kept between the turns until then.
    #[test]
    fn a_load_ends_the_recording() {
        let file = path("loaded");
        let mut tape = Tape::Record(Recorder::new(file.clone(), b"s", 1, ("", &[])));
        tape.skipped(replay::Skipped::Message);
        assert_eq!(tape.watch_faster(true), None, "nothing is watched");
        assert!(tape.loaded_over(), "one was recorded");
        assert!(matches!(tape, Tape::Off) && !tape.loaded_over(), "and no more");
        let bytes = std::fs::read(&file).unwrap();
        assert_eq!(bytes[bytes.len() - 2..], [4, 2], "what was recorded by then");
        std::fs::remove_file(&file).unwrap();
    }

    /// The ticks due while watching: the world's own time counts as played at the first call,
    /// then a tick each 50 ms at 20 a second, twice as many at twice the pace, half as many at
    /// a rate of 10 from then on only, none while the time stands, and what was owed goes on.
    #[test]
    fn the_ticks_due_follow_the_pace_and_the_rate() {
        let file = path("due");
        Recorder::new(file.clone(), b"s", 1, ("", &[])).write().unwrap();
        let mut playback = Playback::load(&file, b"s").unwrap();
        let at = std::time::Duration::from_millis;
        assert_eq!(playback.due(100, (at(5050), 20)), 101, "from the world's own time");
        playback.owed = 0;
        assert_eq!(playback.due(101, (at(5150), 20)), 103);
        playback.owed = 0;
        playback.set_pace(200);
        assert_eq!(playback.due(103, (at(5200), 20)), 105);
        playback.owed = 0;
        assert_eq!(playback.due(105, (at(5300), 10)), 107, "from here on only");
        assert_eq!(playback.due(105, (at(5300), 10)), 105, "the time stands");
        assert_eq!(playback.due(105, (at(5350), 10)), 108, "with what was owed");
        playback.set_pace(1);
        assert_eq!(playback.pace, super::PACE_MIN, "the slowest");
        std::fs::remove_file(&file).unwrap();
    }

    /// A replay asked for alone starts the game it is of; one that names a game, or any other
    /// command line, stays as it is; one that says nothing, or words that start no game, is
    /// refused.
    #[test]
    fn a_replay_says_what_game_it_is_of() {
        let words = |w: &[&str]| w.iter().map(|w| (*w).to_owned()).collect::<Vec<_>>();
        let file = path("words");
        let game = words(&["--random-map", "a b", "--player", "2"]);
        let write = |game: &[String]| {
            Recorder::new(file.clone(), b"s", 1, ("", game)).write().unwrap();
        };
        write(&game);
        let asked = words(&["--replay", &file, "--mute"]);
        let started = super::arguments_with_start(&asked).unwrap();
        assert_eq!(started, [game, asked.clone()].concat());
        let named = [words(&["--scenario", "x"]), asked.clone()].concat();
        assert_eq!(super::arguments_with_start(&named).unwrap(), named);
        assert_eq!(super::arguments_with_start(&[]).unwrap(), words(&[]));
        write(&words(&["--capture", "x"]));
        assert!(super::arguments_with_start(&asked).unwrap_err().contains("--capture"));
        write(&[]);
        assert!(super::arguments_with_start(&asked).unwrap_err().contains("what game"));
        std::fs::remove_file(&file).unwrap();
        assert!(super::arguments_with_start(&asked).is_err(), "no file");
    }

    /// The settings text is cut to the replay's limit, and a tape names its state.
    #[test]
    fn long_settings_are_cut_and_a_tape_names_itself() {
        let file = path("long");
        let long = "x".repeat(replay::SETTINGS_BYTES_MAX as usize + 100);
        let mut recorder = Recorder::new(file.clone(), b"s", 1, (&long, &[]));
        recorder.write().unwrap();
        let playback = Playback::load(&file, b"s").unwrap();
        assert_eq!(playback.settings.unwrap().len(), replay::SETTINGS_BYTES_MAX as usize);
        drop(recorder);
        std::fs::remove_file(&file).unwrap();
        assert_eq!(format!("{:?}", Tape::Off), "Off");
        let held = Tape::Record(Recorder::new(path("named"), b"s", 1, ("", &[])));
        assert_eq!(format!("{held:?}"), "Record");
        drop(held);
        std::fs::remove_file(path("named")).unwrap();
    }
}
