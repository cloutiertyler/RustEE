//! Playing a song: DirectMusic's style composer over a segment, as far as the game's eight
//! songs need it, into the [`synth`](crate::synth). The segment gives the tempo, the time
//! signature, the chord, the groove level and the band; the style gives the patterns. At each
//! pattern's end the next is chosen for the groove level (the command track's plus the game's
//! intensity, `notes/sound.md` 7.1): of the groove patterns whose range holds the level, the
//! longest that fits the measures left before the segment starts over, at random among equals.
//! Each of its part references picks a variation, and the part's notes are mapped onto the chord
//! and played on the reference's channel with the band's instrument. At the segment's end it
//! starts over, as the game repeats it.
//!
//! Time is DirectMusic's music time, 768 ticks a quarter note, kept exactly: the clock counts
//! units of 1 / (6000 × rate) tick and advances by the tempo in hundredths times 768 a frame.
//! Notes start at their exact frame inside the synthesizer's blocks.

#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss,
    reason = "music time, frames and curve values move between integer widths and f32 in range"
)]

use crate::dls::{Collection, DlsError, Patch};
use crate::random::Random;
use crate::segment::{Chord, Segment, SegmentError, TimeSignature};
use crate::style::{PLAY_PART, REFERENCES_MAX, Style, StyleError, key_of};
use crate::synth::{BLOCK, CHANNELS, NoteOn, Sets, Synth, clip_into};

/// Errors reading a song's three files.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SongError {
    Segment(SegmentError),
    Style(StyleError),
    Collection(DlsError),
}

/// A song's files, read.
#[derive(Clone, Copy, Debug)]
pub struct Song<'a> {
    pub segment: Segment<'a>,
    pub style: Style<'a>,
    /// Its own collection and the system's General MIDI set.
    pub sets: Sets<'a>,
}

impl<'a> Song<'a> {
    /// The song of a segment, a style and a collection, with no General MIDI set.
    pub fn parse(segment: &'a [u8], style: &'a [u8], dls: &'a [u8]) -> Result<Song<'a>, SongError> {
        let song = Song {
            segment: Segment::parse(segment).map_err(SongError::Segment)?,
            style: Style::parse(style).map_err(SongError::Style)?,
            sets: Sets {
                own: Collection::parse(dls).map_err(SongError::Collection)?,
                general: None,
            },
        };
        assert!(song.segment.length > 0, "a segment lasts");
        assert!(song.style.time_signature.grids > 0, "a style's grid");
        Ok(song)
    }

    /// The song with the General MIDI set `dls` holds for the band entries that name no
    /// collection: DirectMusic's loader gives those the system's default collection. Bytes that
    /// are not a collection leave the song as it was, those channels silent.
    pub fn with_general(mut self, dls: &'a [u8]) -> Song<'a> {
        self.sets.general = Collection::parse(dls).ok();
        assert!(self.segment.length > 0, "a segment lasts");
        assert!(self.sets.general.is_none() || !dls.is_empty(), "a set from a file");
        self
    }
}

/// One part reference of the pattern playing, resolved: where its notes and curves are in the
/// style, its channel and the variation drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Slot {
    channel: u8,
    notes: (u32, u32),
    note_bytes: u16,
    curves: (u32, u32),
    curve_bytes: u16,
    time_signature: TimeSignature,
    play_mode: u8,
    variation: u32,
}

const EMPTY_SLOT: Slot = Slot {
    channel: 0,
    notes: (0, 0),
    note_bytes: crate::style::NOTE_BYTES as u16,
    curves: (0, 0),
    curve_bytes: crate::style::CURVE_BYTES as u16,
    time_signature: TimeSignature { beats: 4, beat: 4, grids: 4 },
    play_mode: 0,
    variation: 1,
};

/// The pattern playing: which, from which tick of the segment, for how long, and its slots.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Instance {
    pattern: u16,
    start: u64,
    ticks: u64,
    slots: [Slot; REFERENCES_MAX],
    count: u8,
    serial: u32,
}

/// What a song is doing: its synthesizer, its clock and the pattern playing.
#[derive(Clone, Debug)]
pub struct Performance {
    synth: Synth,
    rate: u32,
    /// Clock units a frame: the tempo in hundredths times 768.
    step: u64,
    /// Clock units a tick: 6000 times the rate.
    unit: u64,
    clock: u64,
    length: u64,
    measure: u64,
    chord: Chord,
    groove: u8,
    intensity: u8,
    instance: Option<Instance>,
    random: Random,
    serial: u32,
    volume: f32,
    target: f32,
    fade_per_frame: f32,
}

/// Bounds of a block's walk across pattern and segment ends.
const BOUNDARIES_MAX: u32 = 8;

impl Performance {
    /// A performance of `song` at output `rate`, its band applied, drawing its choices from
    /// `seed`; it starts at full volume.
    pub fn new(song: &Song<'_>, rate: u32, seed: u32) -> Performance {
        let tempo = (song.segment.tempo * 100.0 + 0.5) as u64;
        let mut made = Performance {
            synth: Synth::new(rate),
            rate,
            step: tempo.max(1) * u64::from(crate::segment::TICKS_PER_QUARTER),
            unit: 6000 * u64::from(rate),
            clock: 0,
            length: u64::from(song.segment.length),
            measure: u64::from(song.segment.time_signature.measure_ticks()),
            chord: song.segment.chord,
            groove: song.segment.groove,
            intensity: 0,
            instance: None,
            random: Random::new(seed),
            serial: 0,
            volume: 1.0,
            target: 1.0,
            fade_per_frame: 0.0,
        };
        made.apply_band(song);
        assert!(made.step > 0 && made.unit > 0, "time moves");
        assert!(made.length > 0, "a segment lasts");
        made
    }

    /// The segment's band onto the channels: each entry's instrument from the collection, or from
    /// the General MIDI set for an entry without a reference (silent on a machine without one:
    /// the game's files do not carry it), volume, pan and transposition.
    fn apply_band(&mut self, song: &Song<'_>) {
        let mut applied = 0u32;
        for entry in song.segment.band.instruments() {
            let Ok(index) = usize::try_from(entry.channel) else { continue };
            let Some(channel) = self.synth.channels.get_mut(index) else { continue };
            if let Some(patch) = entry.patch {
                channel.general = !entry.referenced;
                let set = song.sets.of(channel.general);
                channel.instrument = set.and_then(|s| s.find(Patch::of_band(patch)));
            }
            channel.volume = entry.volume.map_or(channel.volume, |v| v.min(127));
            channel.pan = entry.pan.map_or(channel.pan, |p| p.min(127));
            channel.transpose = entry.transpose;
            applied += 1;
        }
        assert!(applied as usize <= CHANNELS * 4, "a bounded band");
        assert!(self.synth.channels.iter().all(|c| c.volume < 128 && c.pan < 128));
    }

    /// The game's intensity (`SEConductor::SetIntensity`), the master groove level added to
    /// the command track's at the next pattern.
    pub fn set_intensity(&mut self, intensity: u8) {
        self.intensity = intensity.min(99);
        assert!(self.intensity < 100, "a groove offset");
        assert!(self.groove <= 100, "a groove level");
    }

    /// Moves the volume to `target` (0 to 1) over `milliseconds`.
    pub fn fade_to(&mut self, target: f32, milliseconds: u32) {
        self.target = target.clamp(0.0, 1.0);
        let frames = (u64::from(milliseconds) * u64::from(self.rate) / 1000).max(1);
        self.fade_per_frame = (self.target - self.volume).abs() / frames as f32;
        assert!(self.fade_per_frame >= 0.0, "a rate");
        assert!((0.0..=1.0).contains(&self.target), "a volume");
    }

    /// The volume now.
    pub fn volume(&self) -> f32 {
        assert!(self.volume >= 0.0, "a volume");
        assert!(self.volume <= 1.0, "at most full");
        self.volume
    }

    /// The segment's position in ticks.
    pub fn tick(&self) -> u64 {
        let tick = self.clock / self.unit;
        assert!(tick <= self.length, "inside the segment");
        assert!(self.unit > 0, "a unit");
        tick
    }

    /// Voices sounding.
    pub fn sounding(&self) -> u32 {
        let sounding = self.synth.sounding();
        assert!(sounding as usize <= crate::synth::VOICES, "within the voices");
        assert!(self.rate > 0, "a rate");
        sounding
    }

    /// The pattern playing, by its position among the style's patterns.
    pub fn pattern(&self) -> Option<u16> {
        let pattern = self.instance.map(|i| i.pattern);
        assert!(self.instance.is_none_or(|i| i.ticks > 0), "a pattern lasts");
        assert!(self.instance.is_none_or(|i| usize::from(i.count) <= REFERENCES_MAX));
        pattern
    }

    /// The groove level the next pattern is chosen for.
    pub fn groove(&self) -> u8 {
        let level = (u32::from(self.groove) + u32::from(self.intensity)).clamp(1, 100) as u8;
        assert!((1..=100).contains(&level), "a groove level");
        assert!(level >= self.groove.min(100) || self.groove > 100, "the intensity only adds");
        level
    }

    /// Chooses the pattern for tick `start`: of the groove patterns (no embellishment, longer
    /// than a measure) whose groove range is nearest the level (holding it when any does), the
    /// longest that fits the measures left, else the longest; at random among equals.
    fn choose(&mut self, song: &Song<'_>, start: u64) -> Option<(u16, u32)> {
        let level = self.groove();
        let left = (self.length.saturating_sub(start) / self.measure.max(1)) as u32;
        let distance = |p: &crate::style::Pattern<'_>| {
            if level < p.groove_low {
                p.groove_low - level
            } else {
                level.saturating_sub(p.groove_high)
            }
        };
        let style = song.style;
        let candidates =
            || style.patterns().enumerate().filter(|(_, p)| p.embellishment == 0 && p.measures > 1);
        let nearest = candidates().map(|(_, p)| distance(&p)).min()?;
        let near = || candidates().filter(move |(_, p)| distance(p) == nearest);
        let fits = near().map(|(_, p)| u32::from(p.measures)).filter(|m| *m <= left).max();
        let longest = near().map(|(_, p)| u32::from(p.measures)).max()?;
        let length = fits.unwrap_or(longest);
        let equals = || near().filter(move |(_, p)| u32::from(p.measures) == length);
        let count = equals().count() as u32;
        let pick = self.random.below(count.max(1));
        let chosen = equals().nth(pick as usize).map(|(n, _)| n as u16)?;
        assert!(count > 0, "the longest exists");
        assert!(pick < count, "one of them");
        Some((chosen, length))
    }

    /// Starts pattern `pattern` at tick `start`: its references resolved and their variations
    /// drawn (references sharing a lock share a draw).
    fn begin(&mut self, song: &Song<'_>, pattern: u16, start: u64) {
        let Some(found) = song.style.patterns().nth(usize::from(pattern)) else { return };
        let mut locks = [u32::MAX; 256];
        let mut instance = Instance {
            pattern,
            start,
            ticks: u64::from(found.ticks()),
            slots: [EMPTY_SLOT; REFERENCES_MAX],
            count: 0,
            serial: self.serial,
        };
        for reference in found.references() {
            let Some(part) = song.style.part(&reference.part) else { continue };
            let Ok(channel) = u8::try_from(reference.channel) else { continue };
            if usize::from(channel) >= CHANNELS {
                continue;
            }
            let lock = usize::from(reference.lock);
            let draw = if reference.lock != 0 && locks[lock] != u32::MAX {
                locks[lock]
            } else if reference.random == 0 {
                self.serial
            } else {
                self.random.below(1 << 16)
            };
            locks[lock] = draw;
            let valid = u32::from(part.variations.max(1));
            instance.slots[usize::from(instance.count)] = Slot {
                channel,
                notes: song.style.locate(part.notes),
                note_bytes: part.note_bytes as u16,
                curves: song.style.locate(part.curves),
                curve_bytes: part.curve_bytes as u16,
                time_signature: part.time_signature,
                play_mode: part.play_mode,
                variation: 1 << (draw % valid),
            };
            instance.count += 1;
        }
        self.serial = self.serial.wrapping_add(1);
        assert!(usize::from(instance.count) <= REFERENCES_MAX, "within the slots");
        assert!(instance.ticks > 0, "a pattern lasts");
        self.instance = Some(instance);
    }

    /// Renders signed 16-bit stereo into `out`, replacing what is there.
    pub fn render(&mut self, song: &Song<'_>, out: &mut [i16]) {
        assert_eq!(out.len() % 2, 0, "whole frames");
        let mut mix = [0.0f32; BLOCK * 2];
        for chunk in out.chunks_mut(BLOCK * 2) {
            let frames = chunk.len() / 2;
            self.events(song, frames as u64);
            let mix = &mut mix[..chunk.len()];
            mix.fill(0.0);
            self.synth.render_block(&song.sets, mix);
            let before = self.volume;
            let moved = (self.fade_per_frame * frames as f32).min((self.target - before).abs());
            self.volume = if self.target > before { before + moved } else { before - moved };
            clip_into(mix, chunk, (before, self.volume));
        }
        assert!(self.volume >= 0.0 && self.volume <= 1.0, "a volume");
    }

    /// Plays the notes and curves due in the next `frames`, across pattern and segment ends.
    fn events(&mut self, song: &Song<'_>, frames: u64) {
        let end = self.clock + frames * self.step;
        let mut from = self.clock;
        // Frames already behind `from` within this block, in clock units, after a wrap.
        let mut behind = 0u64;
        let mut to = end;
        for _ in 0..BOUNDARIES_MAX {
            if self.instance.is_none() {
                let start = from.div_ceil(self.unit).min(self.length.saturating_sub(1));
                match self.choose(song, start) {
                    Some((pattern, _)) => self.begin(song, pattern, start),
                    None => break,
                }
            }
            let Some(instance) = self.instance else { break };
            let pattern_end = (instance.start + instance.ticks) * self.unit;
            let segment_end = self.length * self.unit;
            let until = to.min(pattern_end).min(segment_end);
            self.play(song, &instance, (from, until), behind + from - self.clock.min(from));
            if until == to {
                break;
            }
            self.instance = None;
            if until == segment_end && segment_end < to {
                to -= segment_end;
                behind += segment_end - self.clock.min(segment_end);
                self.clock = 0;
                from = 0;
            } else {
                from = until;
            }
        }
        self.clock = to.min(self.length * self.unit);
        if self.clock >= self.length * self.unit {
            self.clock = 0;
            self.instance = None;
        }
        assert!(self.clock < self.length * self.unit, "inside the segment");
        assert!(frames <= BLOCK as u64, "one block");
    }

    /// Starts the instance's notes whose start falls in `range` (clock units) and moves its
    /// curves to the range's end; `offset` is how far into the block the range's start lies.
    fn play(&mut self, song: &Song<'_>, instance: &Instance, range: (u64, u64), offset: u64) {
        assert!(range.0 <= range.1, "an ordered range");
        assert!(usize::from(instance.count) <= REFERENCES_MAX, "within the slots");
        for (n, slot) in instance.slots[..usize::from(instance.count)].iter().enumerate() {
            let part = crate::style::Part {
                time_signature: slot.time_signature,
                variations: 1,
                play_mode: slot.play_mode,
                notes: song.style.slice(slot.notes),
                note_bytes: usize::from(slot.note_bytes),
                curves: song.style.slice(slot.curves),
                curve_bytes: usize::from(slot.curve_bytes),
            };
            self.notes(song, instance, (n, slot, &part), (range, offset));
            self.curves(instance, (slot, &part), range);
        }
    }

    /// A slot's notes starting in `range`.
    fn notes(
        &mut self,
        song: &Song<'_>,
        instance: &Instance,
        (n, slot, part): (usize, &Slot, &crate::style::Part<'_>),
        (range, offset): ((u64, u64), u64),
    ) {
        let start = instance.start as i64;
        for index in 0..part.note_count() {
            let note = part.note(index);
            if note.variations & slot.variation == 0 {
                continue;
            }
            let seed = mix(instance.serial, n as u32, index);
            let jitter = spread(seed, note.time_range);
            let at = (start + part.time_signature.at(note.grid, note.offset) + jitter).max(start);
            let at = at as u64 * self.unit;
            if at < range.0 || at >= range.1 {
                continue;
            }
            let mode = if note.play_mode == PLAY_PART { part.play_mode } else { note.play_mode };
            let Some(key) = key_of(note.value, mode, &self.chord) else { continue };
            let velocity = (i32::from(note.velocity)
                + spread(seed >> 8, note.velocity_range) as i32)
                .clamp(1, 127) as u8;
            let duration =
                (i64::from(note.duration) + spread(seed >> 16, note.duration_range)).max(1);
            let delay = ((at - range.0 + offset) / self.step).min(BLOCK as u64 - 1) as u32;
            let frames = duration as u64 * self.unit / self.step;
            let on = NoteOn { channel: slot.channel, key, velocity, frames, delay };
            self.synth.note_on(&song.sets, on);
        }
        assert!(range.0 <= range.1, "an ordered range");
        assert!(usize::from(slot.channel) < CHANNELS, "a channel");
    }

    /// A slot's curves at the end of `range`: volume (7), expression (11), pan (10), the
    /// modulation wheel (1) and pitch bend; aftertouch is not played.
    fn curves(
        &mut self,
        instance: &Instance,
        (slot, part): (&Slot, &crate::style::Part<'_>),
        range: (u64, u64),
    ) {
        let now = range.1 as f64 / self.unit as f64;
        let channel = &mut self.synth.channels[usize::from(slot.channel)];
        for index in 0..part.curve_count() {
            let curve = part.curve(index);
            if curve.variations & slot.variation == 0 || !(curve.kind == 3 || curve.kind == 4) {
                continue;
            }
            let start = instance.start as i64 + part.time_signature.at(curve.grid, curve.offset);
            let start = start.max(instance.start as i64) as f64;
            let duration = f64::from(curve.duration.max(1));
            if start > now || start + duration < range.0 as f64 / self.unit as f64 {
                continue;
            }
            let phase = ((now - start) / duration).clamp(0.0, 1.0) as f32;
            let value = shaped(curve.shape, phase, f32::from(curve.start), f32::from(curve.end));
            match (curve.kind, curve.controller) {
                (3, _) => channel.bend = (value - 8192.0).clamp(-8192.0, 8191.0) as i16,
                (4, 7) => channel.volume = value.clamp(0.0, 127.0) as u8,
                (4, 11) => channel.expression = value.clamp(0.0, 127.0) as u8,
                (4, 10) => channel.pan = value.clamp(0.0, 127.0) as u8,
                (4, 1) => channel.wheel = value.clamp(0.0, 127.0) as u8,
                _ => {}
            }
        }
        assert!(channel.volume < 128 && channel.pan < 128, "MIDI values");
        assert!(range.0 <= range.1, "an ordered range");
    }

    /// Releases every note (the song is stopped).
    pub fn stop(&mut self) {
        self.synth.release_all();
        self.instance = None;
        assert!(self.instance.is_none(), "no pattern");
        assert!(self.sounding() as usize <= crate::synth::VOICES, "releasing");
    }
}

/// A curve's value at `phase` (0 to 1) by its shape: linear, instant, exponential, logarithmic
/// or sine.
fn shaped(shape: u8, phase: f32, start: f32, end: f32) -> f32 {
    assert!((0.0..=1.0).contains(&phase), "a phase");
    let eased = match shape {
        1 => 1.0,
        2 => phase * phase * phase * phase,
        3 => {
            // A square root by Newton's steps (core has none).
            let mut root = phase.max(1e-6);
            for _ in 0..8 {
                root = 0.5 * (root + phase / root);
            }
            if phase <= 0.0 { 0.0 } else { root }
        }
        4 => 0.5 * (crate::synth::sine(0.5 * phase - 0.25) + 1.0),
        _ => phase,
    };
    let value = start + (end - start) * eased;
    assert!(eased.is_finite(), "a finite easing");
    value
}

/// A hash of a note's identity, so that its random ranges draw the same whichever block finds
/// it.
fn mix(serial: u32, slot: u32, note: u32) -> u32 {
    let mut h = serial.wrapping_mul(0x9e37_79b9) ^ slot.wrapping_mul(0x85eb_ca6b) ^ note;
    h ^= h >> 16;
    h = h.wrapping_mul(0x7feb_352d);
    h ^= h >> 15;
    h = h.wrapping_mul(0x846c_a68b);
    h ^= h >> 16;
    assert!(u64::from(h) <= u64::from(u32::MAX), "a word");
    assert!(serial == serial.wrapping_add(0), "pure");
    h
}

/// A draw in `[-range / 2, range / 2]` from `seed`'s low byte.
fn spread(seed: u32, range: u8) -> i64 {
    if range == 0 {
        return 0;
    }
    let drawn = i64::from(seed & 0xff) * i64::from(range) / 255 - i64::from(range) / 2;
    assert!(drawn.abs() <= i64::from(range), "within the range");
    assert!(range > 0, "a range");
    drawn
}

#[cfg(test)]
mod tests {
    use super::shaped;

    /// A curve's shapes run from start to end; an instant one is at its end at once.
    #[test]
    fn curves_run_from_start_to_end() {
        for shape in 0..5 {
            assert!((shaped(shape, 1.0, 10.0, 100.0) - 100.0).abs() < 0.01, "shape {shape} ends");
        }
        assert!((shaped(1, 0.0, 10.0, 100.0) - 100.0).abs() < 0.01, "instant");
        assert!((shaped(0, 0.5, 0.0, 100.0) - 50.0).abs() < 0.01, "linear halfway");
        assert!(shaped(2, 0.5, 0.0, 100.0) < 10.0, "exponential starts slow");
        assert!(shaped(3, 0.25, 0.0, 100.0) > 45.0, "logarithmic starts fast");
    }
}
