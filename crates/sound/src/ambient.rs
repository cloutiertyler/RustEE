//! Ambient sound (`EEAmbientSoundManager`, `notes/sound.md` 6): looping beds that fade toward a
//! target volume and occasional calls, chosen from the time of day and a census of what is on
//! screen. `dbambientsounds` gives each its sound, volumes, fade factors, chance and interval;
//! the ids below are the records the manager looks up by number (`FUN_0051c245`).
//!
//! The manager runs every tenth drawn frame (`FUN_00506262` and the frame counter at +0x58,
//! which `Update_0051adc1` sets ten frames ahead), only while ambience is enabled (the sound
//! option, `SetEnabled`) and not paused (the scenario editor, `Pause_0051a9f0`). Each run
//! classifies the sun into a period, drives the town, creatures, air raid, ocean, forests and
//! daytime beds, then the wind, owl, wolf and dog calls, and steps every bed toward its target.
//! Every random draw is the manager's own generator's, in the original's order, with the call's
//! pitch drawn as the original draws it.

use crate::mixer::{Cue, FULL, Handle, PITCH_ONE};
use crate::placement::{pan_value, pitch_value, volume_of};
use crate::random::Random;

/// Ambient records the manager holds at most, by id.
pub const IDS_MAX: usize = 32;

pub const DAY_TOWN: u8 = 1;
pub const ANGRY_MOB: u8 = 2;
pub const OCEAN: u8 = 3;
pub const NIGHT_TIME: u8 = 7;
pub const AIR_RAID: u8 = 8;
pub const ROOSTER: u8 = 9;
pub const OWL: u8 = 10;
pub const CROW: u8 = 11;
pub const WIND: u8 = 12;
pub const DAYTIME: u8 = 13;
pub const WOLF: u8 = 14;
pub const HAWK: u8 = 15;
pub const DOG: u8 = 18;
pub const GOAT: u8 = 19;
/// The forests, one per kind of tree (`FUN_0051b597`).
pub const FORESTS: [u8; 3] = [20, 21, 22];

/// Drawn frames between the manager's runs (manager +0x60, 10 from the constructor).
pub const FRAMES_PER_UPDATE: u32 = 10;

/// Below this many citizens the town is quiet (`< 4`); each adds `DAT_008257c0` (0.02).
const TOWN_CITIZENS_MIN: u32 = 4;
const MOB_FIGHTERS_MIN: u32 = 5;
const CROWD_STEP: f32 = 0.02;
/// A forest is heard with at least this many trees or this share (`DAT_0082801c`, 0.11).
const FOREST_TREES_MIN: u32 = 160;
const FOREST_SHARE_MIN: f32 = 0.11;
/// A forest's fresh target: `[0.05, maximum + 0.01]` (`DAT_00825508`, `DAT_0082780c`).
const FOREST_LOW: f32 = 0.05;
const FOREST_ABOVE: f32 = 0.01;
/// A bed fading out is cut to silence at or below this (`DAT_0082c65c`).
const FADE_FLOOR: f32 = 0.005;
/// A dog overdue by more than its interval plus this is rescheduled, not heard.
const DOG_GRACE_MILLISECONDS: i64 = 12_000;
/// The ocean: water above 0.7 (`DAT_00825538`), or above 0.2 (`DAT_008254ec`) and above 1.5
/// (`DAT_00827584`) times the tree share.
const OCEAN_ALONE: f32 = 0.7;
const OCEAN_SOME: f32 = 0.2;
const OCEAN_OVER_TREES: f32 = 1.5;
/// The rooster crows by day only while the sun is at most this (`DAT_0082c67c`).
const ROOSTER_SUN_MAX: f32 = 0.07;

/// The pitch ranges of the calls (`.rdata` constants beside each draw) **[sure]**.
const PITCH_ROOSTER: (f32, f32) = (0.9, 1.062);
const PITCH_CROW: (f32, f32) = (0.865, 1.066);
const PITCH_GOAT: (f32, f32) = (0.805, 1.096);
const PITCH_HAWK: (f32, f32) = (0.825, 1.11);
const PITCH_WIND: (f32, f32) = (0.8, 1.065);
const PITCH_OWL: (f32, f32) = (0.9, 1.065);
const PITCH_WOLF: (f32, f32) = (0.795, 1.125);
const PITCH_DOG: (f32, f32) = (0.6, 1.2);

const _: () = assert!((DOG as usize) < IDS_MAX);
const _: () = assert!((FORESTS[2] as usize) < IDS_MAX);
const _: () = assert!(FRAMES_PER_UPDATE > 0);

/// One `dbambientsounds` record, with its sound's looping byte (`dbsounds` +0x78, which
/// `AcquireVoice` copies to the bed).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Record {
    /// The `dbsounds` position it plays.
    pub sound: u16,
    pub volume_maximum: f32,
    pub volume_start: f32,
    pub fade_in: f32,
    pub fade_out: f32,
    pub chance: f32,
    pub interval_milliseconds: u32,
    pub looping: bool,
}

/// The time of day as the manager divides the sun's position (`UpdateTimeOfDay`, 0051c7c6),
/// numbered as the manager stores it at +0x54 **[sure]**.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Daylight {
    Dawn = 1,
    Dusk = 2,
    Day = 3,
    Night = 4,
}

impl Daylight {
    pub fn of(sun: f32) -> Daylight {
        assert!(sun.is_finite(), "a sun position");
        let daylight = match sun {
            s if s >= 0.955 => Daylight::Dawn,
            s if s >= 0.5 => Daylight::Night,
            s if s >= 0.452 => Daylight::Dusk,
            _ => Daylight::Day,
        };
        assert!(sun >= 0.5 || matches!(daylight, Daylight::Day | Daylight::Dusk));
        daylight
    }

    /// Whether the day's calls (wind, crows, goats, hawks) and the forests are heard.
    fn light(self) -> bool {
        let light = matches!(self, Daylight::Dawn | Daylight::Day);
        assert_eq!(light, !matches!(self, Daylight::Dusk | Daylight::Night));
        assert!(light || self != Daylight::Day, "the day is light");
        light
    }
}

/// Which forest the trees on screen make (census +0x2c: the kind of the first tree counted that
/// stands in a forest, `game::forest_areas::Forest::kind`). Kind 2 plays the second forest,
/// kind 3 the third, any other the first.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Forest {
    #[default]
    NewEngland,
    Jungle,
    Desert,
}

/// What is on screen this frame (`FUN_0051a4c5` and `FUN_0051a5d5` count it as objects are
/// drawn): citizens, units fighting, farms, goats, eagles, enemy bombers, trees and their kind;
/// and what the terrain mesh says of the view (the map's +0x1c), from which the shares of water
/// and of trees come: its count of visible tiles (`GETerrainMesh::GetNumVisibleTiles`, the map's
/// +0x17c6f4) and the light on its water (`GetVisibileWaterTilePercentage`, +0x17b5a0).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Census {
    pub citizens: u32,
    pub fighting: u32,
    pub farms: u32,
    pub goats: u32,
    pub eagles: u32,
    pub enemy_bombers: u32,
    pub trees: u32,
    pub forest: Option<Forest>,
    /// The tiles in view, explored or not.
    pub tiles: u32,
    /// The light on the corners of the water tiles in view, in eighths
    /// (`GETerrainMesh::UpdateFogOfWar`, lle:1003c9f2): each corner once, two for each of the four
    /// tiles around it that is seen and one for each only explored, or all eight for a person
    /// who sees the whole map.
    pub water_eighths: u32,
}

impl Census {
    /// The share of the view that is water and the share that is trees.
    fn shares(&self) -> (f32, f32) {
        assert!(self.tiles > 0 || self.water_eighths == 0, "water is on tiles");
        #[allow(clippy::cast_precision_loss, reason = "counts of a screen")]
        let share = |n: u32| if self.tiles == 0 { 0.0 } else { n as f32 / self.tiles as f32 };
        let shares = (share(self.water_eighths) / 8.0, share(self.trees));
        // Water passes 1 where a view is all sea: it counts the tiles' corners, and a view has
        // more corners than tiles.
        assert!(shares.0 >= 0.0 && shares.0.is_finite(), "a share");
        shares
    }
}

/// Where sounds go: the mixer behind the app's bank, or a test's recorder.
pub trait Output {
    /// Starts the `dbsounds` record `sound` as `cue` asks.
    fn start(&mut self, sound: u16, cue: Cue) -> Option<Handle>;
    /// Sets a playing voice's volume; false if it has ended.
    fn set(&mut self, handle: Handle, volume: u32) -> bool;
    fn stop(&mut self, handle: Handle);
}

/// A bed's state: its volume now (+0x18), the volume it fades toward (+0x1c), and its voice
/// (+0xc), kept until the bed is silenced even if a one-shot sound has ended.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Bed {
    current: f32,
    target: f32,
    voice: Option<Handle>,
}

/// The ambient manager.
#[derive(Debug)]
pub struct Ambience {
    records: [Option<Record>; IDS_MAX],
    beds: [Bed; IDS_MAX],
    /// Per id, the clock (milliseconds) before which it is not played again (record +0x44).
    next: [u32; IDS_MAX],
    /// The period the handlers last ran for (+0x54); `None` is the 0 the manager starts with
    /// and resets dusk to after every run, so dusk's handler runs every time.
    daylight: Option<Daylight>,
    random: Random,
    /// The ambient sound option (+100) and the editor's pause (+0x65).
    enabled: bool,
    paused: bool,
    /// Drawn frames counted (+0x58) and the frame the next run waits for (+0x5c).
    frames: u32,
    due: u32,
}

impl Ambience {
    /// A manager with no records, drawing from `seed` (the original seeds from the clock as it
    /// loads the records), disabled until the game's set-up enables it (`SetEnabled`).
    pub fn new(seed: u32) -> Ambience {
        let made = Ambience {
            records: [None; IDS_MAX],
            beds: [Bed::default(); IDS_MAX],
            next: [0; IDS_MAX],
            daylight: None,
            random: Random::new(seed),
            enabled: false,
            paused: false,
            frames: 0,
            due: 0,
        };
        assert!(made.records.iter().all(Option::is_none), "no records yet");
        assert!(made.beds.iter().all(|b| b.voice.is_none()), "silent");
        made
    }

    /// Holds `record` under `id` (`CopyFromRecord_0051a316`); ids outside the table are
    /// ignored (as the loader skips negative ones). Returns whether it was held.
    pub fn set_record(&mut self, id: i32, record: Record) -> bool {
        let Some(slot) = usize::try_from(id).ok().filter(|i| *i > 0 && *i < IDS_MAX) else {
            return false;
        };
        assert!(record.fade_out <= 1.0, "a fade out shrinks");
        self.records[slot] = Some(record);
        self.beds[slot] = Bed::default();
        assert!(self.records[slot].is_some(), "held");
        true
    }

    fn record(&self, id: u8) -> Option<Record> {
        assert!(usize::from(id) < IDS_MAX, "an id of the table");
        let record = self.records[usize::from(id)];
        assert!(record.is_none_or(|r| r.volume_maximum >= 0.0), "volumes are not negative");
        record
    }

    /// The volume `id`'s bed fades toward now.
    pub fn target(&self, id: u8) -> f32 {
        assert!(usize::from(id) < IDS_MAX, "an id of the table");
        let target = self.beds[usize::from(id)].target;
        assert!(target >= 0.0, "a volume");
        target
    }

    /// Whether `id`'s bed holds a voice.
    pub fn voiced(&self, id: u8) -> bool {
        assert!(usize::from(id) < IDS_MAX, "an id of the table");
        let voiced = self.beds[usize::from(id)].voice.is_some();
        assert!(!voiced || self.records[usize::from(id)].is_some(), "only records sound");
        voiced
    }

    /// Sets `id`'s target, clamped to its maximum and to silence (`SetTargetVolume_0051c72b`).
    fn aim(&mut self, id: u8, volume: f32) {
        let Some(record) = self.record(id) else { return };
        let maximum = record.volume_maximum;
        let target = if maximum < volume { maximum } else { volume.max(0.0) };
        self.beds[usize::from(id)].target = target;
        assert!(target <= maximum.max(0.0), "no louder than the maximum");
        assert!(target >= 0.0, "not negative");
    }

    /// Silences `id`'s target only if its bed holds a voice, as the town, mob, ocean and
    /// forests are silenced.
    fn hush(&mut self, id: u8) {
        if self.record(id).is_some() && self.voiced(id) {
            self.aim(id, 0.0);
            assert_eq!(self.target(id), 0.0, "silenced");
        }
        assert!(usize::from(id) < IDS_MAX, "an id of the table");
    }
}

impl Ambience {
    /// One drawn frame (the draw's call through `FUN_00506262`): counts it, and every tenth
    /// frame, while enabled and not paused, runs the manager. Returns the calls played.
    pub fn frame(&mut self, census: &Census, sun: f32, now: u32, out: &mut impl Output) -> u32 {
        self.frames = self.frames.wrapping_add(1);
        if self.due > self.frames || !self.enabled || self.paused {
            return 0;
        }
        let calls = self.update(census, sun, now, out);
        self.due = self.frames.wrapping_add(FRAMES_PER_UPDATE);
        assert!(self.enabled && !self.paused, "only an enabled manager runs");
        assert!(self.due > self.frames || self.frames > u32::MAX - FRAMES_PER_UPDATE);
        calls
    }

    /// Whether the next drawn frame leaves the manager waiting, so nobody need count for it.
    pub fn waits(&self) -> bool {
        let waits = self.due > self.frames.wrapping_add(1) || !self.enabled || self.paused;
        assert!(waits || self.enabled, "only an enabled manager runs");
        assert!(waits || !self.paused, "and none paused");
        waits
    }

    /// The ambient option (`SetEnabled`, 0051ae6a): turning it off silences every bed and lets
    /// its voice go; turning it on lets the records' sounds load again (the speaker's bank holds
    /// them here, so nothing is heard until the next run).
    pub fn set_enabled(&mut self, enabled: bool, out: &mut impl Output) {
        if self.enabled == enabled {
            return;
        }
        self.enabled = enabled;
        if !enabled {
            for id in (1..IDS_MAX).rev() {
                let id = u8::try_from(id).expect("small");
                if let Some(record) = self.record(id) {
                    self.sound_bed(id, record, 0.0, out);
                }
            }
        }
        assert_eq!(self.enabled, enabled, "the option is kept");
        assert!(enabled || self.beds.iter().all(|b| b.voice.is_none()), "silent when off");
    }

    /// Stops every bed and zeroes its volumes (`StopAll_0051aef8`, `EEAmbientSound::Stop`).
    pub fn stop_all(&mut self, out: &mut impl Output) {
        for bed in self.beds.iter_mut().rev() {
            if let Some(voice) = bed.voice.take() {
                out.stop(voice);
            }
            *bed = Bed::default();
        }
        assert!(self.beds.iter().all(|b| b.voice.is_none()), "every voice stopped");
        assert!(self.beds.iter().all(|b| b.target == 0.0), "and every target silent");
    }

    /// The scenario editor's pause (`Pause_0051a9f0`): every bed stops and runs wait.
    pub fn pause(&mut self, out: &mut impl Output) {
        self.stop_all(out);
        self.paused = true;
        assert!(self.paused, "paused");
        assert!(self.beds.iter().all(|b| b.voice.is_none()), "silent");
    }

    /// Back from the pause (`Resume_0051af3c`, also at the game's set-up): the next frame runs.
    pub fn resume(&mut self) {
        self.paused = false;
        self.frames = self.due;
        assert!(!self.paused, "running");
        assert_eq!(self.frames, self.due, "due on the next frame");
    }

    /// One run (`Update_0051adc1`): the time of day from `sun`, the census's beds and calls,
    /// the night calls, then every bed a step toward its target, ids from the last down to 1.
    /// `now` is the clock in milliseconds. Returns the calls played.
    pub fn update(&mut self, census: &Census, sun: f32, now: u32, out: &mut impl Output) -> u32 {
        let daylight = Daylight::of(sun);
        let mut calls = 0;
        if self.daylight != Some(daylight) {
            self.daylight = Some(daylight);
            calls += self.enter(daylight, sun, census, now, out);
        }
        calls += self.crowds(census, daylight, now, out);
        calls += self.calls(census, daylight, now, out);
        for id in (1..IDS_MAX).rev() {
            self.fade(u8::try_from(id).expect("small"), out);
        }
        if self.daylight == Some(Daylight::Dusk) {
            self.daylight = None;
        }
        assert!(calls <= 16, "a few calls a frame");
        assert!(self.daylight.is_none() || self.daylight == Some(daylight), "the period kept");
        calls
    }
}

impl Ambience {
    /// A new time of day (`EnterTimeOfDayPeriod`, 0051a6bf): its handler.
    fn enter(
        &mut self,
        daylight: Daylight,
        sun: f32,
        census: &Census,
        now: u32,
        out: &mut impl Output,
    ) -> u32 {
        let maximum = self.record(NIGHT_TIME).map_or(0.0, |r| r.volume_maximum);
        let calls = match daylight {
            Daylight::Day => {
                // `OnDay`: the night bed silenced; a rooster that crows waits its interval.
                self.aim(NIGHT_TIME, 0.0);
                let crowing = sun <= ROOSTER_SUN_MAX && self.due(ROOSTER, now);
                u32::from(crowing && self.crow(census, now, out, false))
            }
            Daylight::Dawn => {
                // `OnDawn`: the night bed at the sun's share of its maximum; the rooster.
                let night = (sun * maximum).max(0.0);
                if self.target(NIGHT_TIME) != night {
                    self.aim(NIGHT_TIME, night);
                }
                u32::from(self.due(ROOSTER, now) && self.crow(census, now, out, true))
            }
            Daylight::Dusk => {
                // `OnDusk`: the night bed rises with the sun, from its start volume up.
                self.dusk(sun);
                0
            }
            Daylight::Night => {
                // `OnNight`: the night bed at its maximum (record 7's +0x20 into its +0x1c).
                self.aim(NIGHT_TIME, maximum);
                0
            }
        };
        assert!(calls <= 1, "one rooster");
        assert!(self.target(NIGHT_TIME) >= 0.0, "a target");
        calls
    }

    /// Dusk's night bed (`OnDusk`, 0051ac04): `(2 × sun − 0.9) × 10` of its maximum, at least
    /// its start volume, at most its maximum.
    fn dusk(&mut self, sun: f32) {
        let Some(record) = self.record(NIGHT_TIME) else { return };
        #[allow(clippy::cast_possible_truncation, reason = "the handler's float")]
        let rising = ((f64::from(sun) * 2.0 - f64::from(0.9f32)) * 10.0) as f32;
        let scaled = record.volume_maximum * rising;
        let floored = if record.volume_start <= scaled { scaled } else { record.volume_start };
        let night = if floored <= record.volume_maximum { floored } else { record.volume_maximum };
        if self.target(NIGHT_TIME) != night {
            self.aim(NIGHT_TIME, night);
        }
        assert!(self.target(NIGHT_TIME) <= record.volume_maximum.max(0.0), "within the maximum");
        assert!(rising.is_finite(), "a share");
    }

    /// The rooster, once due: a draw at most its chance crows, full and centred over farms,
    /// else softer anywhere; its next time is its interval ahead by day (`OnDay` writes
    /// +0x2f0 of the records, the ninth's +0x44), a random share of it at dawn.
    fn crow(&mut self, census: &Census, now: u32, out: &mut impl Output, dawn: bool) -> bool {
        let Some(record) = self.record(ROOSTER) else { return false };
        if self.random.unit() > record.chance {
            return false;
        }
        let (loudness, pan) = if census.farms == 0 {
            (self.random.between(0.35, 0.6), self.random.between(-1.0, 1.0))
        } else {
            (1.0, 0.0)
        };
        let pitch = self.random.between(PITCH_ROOSTER.0, PITCH_ROOSTER.1);
        let played = self.call(record, record.volume_maximum * loudness, pan, pitch, out);
        let interval = record.interval_milliseconds;
        if dawn {
            let share = f64::from(self.random.unit());
            #[allow(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "≤ interval"
            )]
            let wait = (f64::from(interval) * share) as u32;
            self.next[usize::from(ROOSTER)] = now.saturating_add(wait);
        } else {
            self.next[usize::from(ROOSTER)] = now.saturating_add(interval);
        }
        assert!(self.next[usize::from(ROOSTER)] >= now || !dawn, "the next crow waits");
        assert!((0.35..=1.0).contains(&loudness), "a share of the maximum");
        played
    }

    /// Whether `id`'s next time has come (record +0x44 at most now).
    fn due(&self, id: u8, now: u32) -> bool {
        assert!(usize::from(id) < IDS_MAX, "an id of the table");
        let due = self.record(id).is_some() && self.next[usize::from(id)] <= now;
        assert!(!due || self.record(id).is_some(), "only records are due");
        due
    }

    /// Plays `record`'s sound once at `volume`, `pan` and `pitch` (`SESoundManager::Play`).
    fn call(
        &mut self,
        record: Record,
        volume: f32,
        pan: f32,
        pitch: f32,
        out: &mut impl Output,
    ) -> bool {
        let volume = volume_of(volume);
        let cue = Cue {
            sound: record.sound,
            pan: pan_value(pan),
            pitch: pitch_value(pitch),
            ..Cue::plain(volume)
        };
        let started = out.start(record.sound, cue).is_some();
        assert!(volume <= FULL, "a volume");
        assert!(cue.pitch > 0, "a pitch");
        started
    }
}

impl Ambience {
    /// The census's beds and creature calls (`UpdateTownAndCreatureSounds_0051b856`): the town
    /// grows with citizens and gives way to a mob when enough units fight; crows over farms,
    /// goats and hawks by day; the air raid with enemy bombers; the ocean with water; a forest
    /// with trees; and the plain daytime bed when none of those fill the air.
    fn crowds(
        &mut self,
        census: &Census,
        daylight: Daylight,
        now: u32,
        out: &mut impl Output,
    ) -> u32 {
        let start = |me: &Ambience, id| me.record(id).map_or(0.0, |r| r.volume_start);
        if census.citizens < TOWN_CITIZENS_MIN {
            self.hush(DAY_TOWN);
        } else {
            self.aim(DAY_TOWN, crowd(census.citizens, start(self, DAY_TOWN)));
        }
        if census.fighting < MOB_FIGHTERS_MIN {
            self.hush(ANGRY_MOB);
        } else {
            self.aim(DAY_TOWN, 0.0);
            self.aim(ANGRY_MOB, crowd(census.fighting, start(self, ANGRY_MOB)));
        }
        let mut calls = 0;
        let creatures = [
            (census.farms, CROW, PITCH_CROW),
            (census.goats, GOAT, PITCH_GOAT),
            (census.eagles, HAWK, PITCH_HAWK),
        ];
        for (count, id, pitch) in creatures {
            if count > 0 && daylight.light() && self.due(id, now) {
                calls += u32::from(self.creature(id, pitch, now, out));
            }
        }
        if census.enemy_bombers == 0 {
            if self.target(AIR_RAID) != 0.0 {
                self.aim(AIR_RAID, 0.0);
            }
        } else {
            self.aim(AIR_RAID, f32::MAX);
        }
        let (water, trees) = census.shares();
        let ocean = OCEAN_ALONE < water || (OCEAN_SOME < water && trees * OCEAN_OVER_TREES < water);
        if ocean {
            self.aim(OCEAN, f32::MAX);
        } else {
            self.hush(OCEAN);
        }
        let forest = self.forest(census, daylight, now);
        let quiet = forest || ocean || !daylight.light();
        self.aim(DAYTIME, if quiet { 0.0 } else { f32::MAX });
        assert!(calls <= 3, "a call per creature at most");
        assert!(!ocean || self.target(DAYTIME) == 0.0, "the ocean covers the daytime");
        calls
    }

    /// A creature's call (crow, goat, hawk), once due: a draw at most its chance puts off the
    /// next for its interval and plays it at a random pitch, pan and share of its maximum.
    fn creature(&mut self, id: u8, pitch: (f32, f32), now: u32, out: &mut impl Output) -> bool {
        let Some(record) = self.record(id) else { return false };
        if self.random.unit() > record.chance {
            return false;
        }
        self.next[usize::from(id)] = now.saturating_add(record.interval_milliseconds);
        let pitch = self.random.between(pitch.0, pitch.1);
        let pan = self.random.between(-1.0, 1.0);
        let volume = self.random.unit() * record.volume_maximum;
        let played = self.call(record, volume, pan, pitch, out);
        assert!(self.next[usize::from(id)] >= now, "the next call waits");
        assert!(volume <= record.volume_maximum, "within the maximum");
        played
    }

    /// The forests (`UpdateForestSounds_0051b597`): by day, with enough trees, the forest of
    /// the trees' kind takes a fresh random target each interval (or at once when silent) and
    /// the others fall silent; otherwise all are silenced. Returns whether one is heard.
    fn forest(&mut self, census: &Census, daylight: Daylight, now: u32) -> bool {
        let (_, trees) = census.shares();
        let thin = trees < FOREST_SHARE_MIN && census.trees < FOREST_TREES_MIN;
        if !daylight.light() || thin {
            FORESTS.iter().for_each(|id| self.hush(*id));
            assert!(FORESTS.iter().all(|id| !self.voiced(*id) || self.target(*id) == 0.0));
            return false;
        }
        let (heard, others) = match census.forest.unwrap_or_default() {
            Forest::Jungle => (FORESTS[1], [FORESTS[0], FORESTS[2]]),
            Forest::Desert => (FORESTS[2], [FORESTS[1], FORESTS[0]]),
            Forest::NewEngland => (FORESTS[0], [FORESTS[1], FORESTS[2]]),
        };
        if let Some(record) = self.record(heard)
            && (self.target(heard) == 0.0 || self.next[usize::from(heard)] < now)
        {
            self.next[usize::from(heard)] = now.saturating_add(record.interval_milliseconds);
            let high = record.volume_maximum + FOREST_ABOVE;
            let volume = self.random.between(FOREST_LOW, high.max(FOREST_LOW));
            self.aim(heard, volume);
        }
        others.iter().for_each(|id| self.hush(*id));
        assert!(others.iter().all(|id| !self.voiced(*id) || self.target(*id) == 0.0));
        assert!(!others.contains(&heard), "the heard forest is not silenced");
        true
    }
}

impl Ambience {
    /// The calls of `UpdateWindNightAndDogSounds_0051af47`: wind by day; the owl and the wolf
    /// by night; a dog when the town is busy. These play when the draw is *above* the chance.
    fn calls(
        &mut self,
        census: &Census,
        daylight: Daylight,
        now: u32,
        out: &mut impl Output,
    ) -> u32 {
        let (_, trees) = census.shares();
        let mut calls = 0;
        if daylight.light()
            && let Some(record) = self.chance_above(WIND, now)
        {
            let pitch = self.random.between(PITCH_WIND.0, PITCH_WIND.1);
            let pan = self.random.between(-1.0, 1.0);
            let volume = self.random.unit() * record.volume_maximum;
            calls += u32::from(self.call(record, volume, pan, pitch, out));
            self.next[usize::from(WIND)] = now.saturating_add(record.interval_milliseconds);
        }
        if !daylight.light()
            && let Some(record) = self.chance_above(OWL, now)
        {
            // Among few trees the owl is far off, anywhere; among many, near and centred.
            let (loudness, pan) = if trees < FOREST_SHARE_MIN {
                (self.random.between(0.25, 0.65), self.random.between(-1.0, 1.0))
            } else {
                (self.random.between(1.0, 1.3), 0.0)
            };
            let pitch = self.random.between(PITCH_OWL.0, PITCH_OWL.1);
            let volume = loudness * record.volume_maximum;
            calls += u32::from(self.call(record, volume, pan, pitch, out));
            self.next[usize::from(OWL)] = now.saturating_add(record.interval_milliseconds);
        }
        if !daylight.light()
            && let Some(record) = self.chance_above(WOLF, now)
        {
            let pan = self.random.between(-1.0, 1.0);
            let pitch = self.random.between(PITCH_WOLF.0, PITCH_WOLF.1);
            calls += u32::from(self.call(record, record.volume_maximum, pan, pitch, out));
            self.next[usize::from(WOLF)] = now.saturating_add(record.interval_milliseconds);
        }
        calls += self.dog(census, now, out);
        assert!(calls <= 4, "a call each at most");
        assert!(daylight.light() || self.next[usize::from(WIND)] <= now || calls <= 3);
        calls
    }

    /// `id`'s record when it is due and a draw lands above its chance.
    fn chance_above(&mut self, id: u8, now: u32) -> Option<Record> {
        if !self.due(id, now) {
            return None;
        }
        let record = self.record(id)?;
        let drawn = self.random.unit();
        assert!((0.0..=1.0).contains(&drawn), "a draw");
        assert!(record.chance.is_finite(), "a chance");
        (record.chance < drawn).then_some(record)
    }

    /// The dog: with more than three citizens and once due; long overdue, it is rescheduled
    /// within its interval (at least 100 ms ahead) instead of barking; otherwise it barks above
    /// its chance.
    fn dog(&mut self, census: &Census, now: u32, out: &mut impl Output) -> u32 {
        if census.citizens < TOWN_CITIZENS_MIN || !self.due(DOG, now) {
            return 0;
        }
        let Some(record) = self.record(DOG) else { return 0 };
        let interval = record.interval_milliseconds;
        let late = i64::from(now) - i64::from(self.next[usize::from(DOG)]);
        if i64::from(interval) + DOG_GRACE_MILLISECONDS < late {
            let high = i32::try_from(interval).unwrap_or(i32::MAX).max(100);
            let wait = self.random.whole_between(100, high);
            self.next[usize::from(DOG)] = now.saturating_add(wait.unsigned_abs());
            assert!(self.next[usize::from(DOG)] > now, "rescheduled ahead");
            return 0;
        }
        if record.chance >= self.random.unit() {
            return 0;
        }
        let pan = self.random.between(-1.0, 1.0);
        let pitch = self.random.between(PITCH_DOG.0, PITCH_DOG.1);
        let barked = u32::from(self.call(record, record.volume_maximum, pan, pitch, out));
        self.next[usize::from(DOG)] = now.saturating_add(interval);
        assert!(barked <= 1, "one bark");
        assert!(self.next[usize::from(DOG)] >= now, "the next bark waits");
        barked
    }

    /// One step of `id`'s bed toward its target (`StepTowardTarget_0051c77f`): up by its
    /// fade-in factor (from its start volume when silent, `FadeUp_0051a378`), down by its
    /// fade-out factor, cut to silence at the floor (`FadeDown_0051a3a8`).
    fn fade(&mut self, id: u8, out: &mut impl Output) {
        let Some(record) = self.record(id) else { return };
        let bed = self.beds[usize::from(id)];
        if bed.current == bed.target {
            return;
        }
        let next = if bed.current < bed.target {
            let grown =
                if bed.current == 0.0 { record.volume_start } else { record.fade_in * bed.current };
            if bed.target < grown { bed.target } else { grown }
        } else {
            let shrunk = record.fade_out * bed.current;
            let shrunk = if shrunk < bed.target { bed.target } else { shrunk };
            if shrunk <= FADE_FLOOR { 0.0 } else { shrunk }
        };
        self.sound_bed(id, record, next, out);
        let after = self.beds[usize::from(id)];
        assert!(after.current >= 0.0, "a volume");
        assert!(after.current <= bed.current.max(bed.target).max(record.volume_start));
    }

    /// Plays `id`'s bed at `volume` (`ApplyVolume_0051a40b`): silence stops its voice and zeroes
    /// its volumes; a bed with no voice starts at its start volume, centred, at pitch 1, looping
    /// as its sound's byte says; a bed with one has its volume set, even if the voice has ended.
    fn sound_bed(&mut self, id: u8, record: Record, volume: f32, out: &mut impl Output) {
        let bed = &mut self.beds[usize::from(id)];
        if volume <= 0.0 {
            if let Some(voice) = bed.voice.take() {
                out.stop(voice);
            }
            *bed = Bed::default();
            assert!(bed.voice.is_none(), "stopped");
            return;
        }
        match bed.voice {
            Some(voice) => {
                bed.current = volume;
                out.set(voice, volume_of(volume));
            }
            None => {
                bed.current = record.volume_start;
                let cue = Cue {
                    sound: record.sound,
                    looping: record.looping,
                    pitch: PITCH_ONE,
                    ..Cue::plain(volume_of(record.volume_start))
                };
                bed.voice = out.start(record.sound, cue);
            }
        }
        assert!(bed.current > 0.0 || record.volume_start <= 0.0, "a sounding bed");
        assert!(bed.current.is_finite(), "a volume");
    }
}

/// A crowd's bed: its start volume and a step per member (`count × 0.02 + start`).
fn crowd(count: u32, start: f32) -> f32 {
    #[allow(clippy::cast_precision_loss, reason = "screen counts")]
    let added = count as f32 * CROWD_STEP;
    assert!(added >= 0.0, "crowds only add");
    assert!(count == 0 || added > 0.0, "a member adds");
    added + start
}

#[cfg(test)]
mod tests;
