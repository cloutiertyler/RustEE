//! Downloadable Sounds level 1 collections (`.dls`), the instruments a DirectMusic band plays:
//! instruments named by bank and program, each a set of key ranges (regions) over mono PCM waves
//! with their unity note, tuning, gain and loop, and an articulation (envelope and LFO) for the
//! instrument or a region. The waves sit in a pool (`wvpl`) found through a table of offsets
//! (`ptbl`). Read from borrowed bytes on access; nothing is copied.
//!
//! What the game's eight collections hold (all level 1): 9 to 13 melodic instruments and at most
//! one drum kit each, 16-bit mono waves at 22,050, 44,100 or 48,000 Hz, forward loops only, and
//! articulations of instrument level that set the volume envelope (attack, decay, sustain,
//! release, velocity to attack, key to decay) and the LFO (frequency, delay, to volume and to
//! pitch). `notes/sound.md` 7.4.

use crate::riff::{Chunk, file, i32_at, u16_at, u32_at};

/// Errors reading a collection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DlsError {
    NotDls,
    /// No instrument list, wave pool or pool table.
    Missing,
}

/// Instruments a collection may hold for lookups to walk.
pub const INSTRUMENTS_MAX: u16 = 256;
/// Regions an instrument may hold.
pub const REGIONS_MAX: u32 = 128;

/// Which instrument a band asks for: the bank select's two halves, the program and whether it
/// is a drum kit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Patch {
    pub msb: u8,
    pub lsb: u8,
    pub program: u8,
    pub drum: bool,
}

impl Patch {
    /// A DirectMusic patch (`DMUS_IO_INSTRUMENT.dwPatch`): MSB in bits 16 to 22, LSB in 8 to 14,
    /// the program below, the drum flag in bit 31.
    pub fn of_band(patch: u32) -> Patch {
        let made = Patch {
            msb: (patch >> 16 & 0x7f) as u8,
            lsb: (patch >> 8 & 0x7f) as u8,
            program: (patch & 0x7f) as u8,
            drum: patch >> 31 == 1,
        };
        assert!(made.msb < 128 && made.lsb < 128, "seven-bit bank halves");
        assert!(made.program < 128, "a seven-bit program");
        made
    }

    /// A DLS instrument header's locale (`ulBank`, `ulInstrument`): MSB in bits 8 to 14, LSB
    /// in 0 to 6, the drum flag in bit 31.
    fn of_locale(bank: u32, instrument: u32) -> Patch {
        let made = Patch {
            msb: (bank >> 8 & 0x7f) as u8,
            lsb: (bank & 0x7f) as u8,
            program: (instrument & 0x7f) as u8,
            drum: bank >> 31 == 1,
        };
        assert!(made.msb < 128 && made.lsb < 128, "seven-bit bank halves");
        assert!(made.program < 128, "a seven-bit program");
        made
    }
}

/// A connection's scale meaning "none" (`0x80000000`): a time of zero.
pub const TIME_ZERO: i32 = i32::MIN;

/// An articulation, every value in the file's own units (times in timecents, levels in tenths
/// of a percent, gains in centibels, pitches in cents, all times 65,536), with level 1's
/// defaults where the file is silent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Articulation {
    pub attack: i32,
    pub decay: i32,
    pub sustain: i32,
    pub release: i32,
    /// Added to the attack per unit of velocity (velocity / 128).
    pub velocity_to_attack: i32,
    /// Added to the decay per unit of key (key / 128).
    pub key_to_decay: i32,
    /// The LFO's frequency as an absolute pitch (cents from 8.176 Hz... see `synth`).
    pub lfo_frequency: i32,
    pub lfo_delay: i32,
    pub lfo_to_gain: i32,
    pub lfo_to_pitch: i32,
    /// The modulation wheel's share of the LFO's depth on pitch.
    pub wheel_to_pitch: i32,
}

/// Level 1's defaults: no attack, decay or release time, full sustain, a 5 Hz LFO after 10 ms,
/// reaching neither gain nor pitch.
pub const DEFAULT_ARTICULATION: Articulation = Articulation {
    attack: TIME_ZERO,
    decay: TIME_ZERO,
    sustain: 1000 << 16,
    release: TIME_ZERO,
    velocity_to_attack: 0,
    key_to_decay: 0,
    lfo_frequency: -55_791_973,
    lfo_delay: -522_494_111,
    lfo_to_gain: 0,
    lfo_to_pitch: 0,
    wheel_to_pitch: 0,
};

impl Articulation {
    /// Applies an `art1` chunk's connection blocks over `self`. Blocks of other sources and
    /// destinations (the pitch envelope, which level 1 connects to nothing by default) are kept
    /// out.
    fn apply(&mut self, art: &[u8]) {
        let header = u32_at(art, 0).unwrap_or(8) as usize;
        let count = u32_at(art, 4).unwrap_or(0).min(64);
        let mut applied = 0u32;
        for n in 0..count as usize {
            let at = header + n * 12;
            let (Some(source), Some(control), Some(target), Some(scale)) =
                (u16_at(art, at), u16_at(art, at + 2), u16_at(art, at + 4), i32_at(art, at + 8))
            else {
                break;
            };
            let slot = match (source, control, target) {
                (0, 0, 0x0206) => &mut self.attack,
                (0, 0, 0x0207) => &mut self.decay,
                (0, 0, 0x020a) => &mut self.sustain,
                (0, 0, 0x0209) => &mut self.release,
                (2, 0, 0x0206) => &mut self.velocity_to_attack,
                (3, 0, 0x0207) => &mut self.key_to_decay,
                (0, 0, 0x0104) => &mut self.lfo_frequency,
                (0, 0, 0x0105) => &mut self.lfo_delay,
                (1, 0, 0x0001) => &mut self.lfo_to_gain,
                (1, 0, 0x0003) => &mut self.lfo_to_pitch,
                (1, 0x81, 0x0003) => &mut self.wheel_to_pitch,
                _ => continue,
            };
            *slot = scale;
            applied += 1;
        }
        assert!(applied <= count, "a block applies once");
        assert!(header >= 8 || art.len() < 8, "a header holds its size and count");
    }
}

/// A wave's playing parameters (`wsmp`): the key it sounds at unpitched, its fine tuning in
/// cents, its gain in centibels times 65,536, and its loop (start and length in frames).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sample {
    pub unity: u8,
    pub fine_cents: i16,
    pub gain: i32,
    pub looped: Option<(u32, u32)>,
}

impl Sample {
    fn parse(body: &[u8]) -> Option<Sample> {
        let size = u32_at(body, 0)? as usize;
        let unity = u16_at(body, 4)?;
        let fine = u16_at(body, 6)?;
        let gain = i32_at(body, 8)?;
        let loops = u32_at(body, 16)?;
        let looped = if loops > 0 {
            let start = u32_at(body, size + 8)?;
            let length = u32_at(body, size + 12)?;
            (length > 0).then_some((start, length))
        } else {
            None
        };
        let sample = Sample {
            unity: u8::try_from(unity.min(127)).unwrap_or(60),
            fine_cents: i16::from_le_bytes(fine.to_le_bytes()),
            gain,
            looped,
        };
        assert!(sample.unity < 128, "a MIDI key");
        assert!(sample.looped.is_none_or(|(_, l)| l > 0), "a loop has a length");
        Some(sample)
    }
}

/// A region found for a key: the wave it plays, its sample parameters (the region's own or the
/// wave's), its exclusive group and its articulation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Region {
    pub wave: u32,
    pub sample: Sample,
    pub group: u16,
    pub articulation: Articulation,
}

/// A wave of the pool: its rate and its signed 16-bit mono frames (8-bit waves are widened by
/// the reader of `frame`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Wave<'a> {
    pub rate: u32,
    pub bits: u16,
    pub data: &'a [u8],
    pub sample: Option<Sample>,
}

impl Wave<'_> {
    pub fn frames(&self) -> u32 {
        let width = u32::from(self.bits / 8);
        assert!(width == 1 || width == 2, "8 or 16 bits");
        let frames = u32::try_from(self.data.len()).unwrap_or(u32::MAX) / width;
        assert!(u64::from(frames) * u64::from(width) <= self.data.len() as u64, "whole frames");
        frames
    }
}

/// A collection over its file's bytes.
#[derive(Clone, Copy, Debug)]
pub struct Collection<'a> {
    instruments: Chunk<'a>,
    cues: &'a [u8],
    pool: &'a [u8],
}

impl<'a> Collection<'a> {
    pub fn parse(bytes: &'a [u8]) -> Result<Collection<'a>, DlsError> {
        let outer = file(bytes, b"DLS ").ok_or(DlsError::NotDls)?;
        let instruments = outer.list(b"lins").ok_or(DlsError::Missing)?;
        let table = outer.find(b"ptbl").ok_or(DlsError::Missing)?;
        let pool = outer.list(b"wvpl").ok_or(DlsError::Missing)?;
        let header = u32_at(table.body, 0).ok_or(DlsError::Missing)? as usize;
        let count = u32_at(table.body, 4).ok_or(DlsError::Missing)? as usize;
        let cues = table.body.get(header..).unwrap_or(&[]);
        let cues = &cues[..cues.len().min(count.saturating_mul(4)) / 4 * 4];
        let collection = Collection { instruments, cues, pool: pool.body };
        assert_eq!(collection.cues.len() % 4, 0, "whole offsets");
        assert!(collection.pool.len() <= bytes.len(), "the pool is inside the file");
        Ok(collection)
    }

    /// The number of waves in the pool table.
    pub fn waves(&self) -> u32 {
        let count = u32::try_from(self.cues.len() / 4).unwrap_or(u32::MAX);
        assert_eq!(self.cues.len() % 4, 0, "whole offsets");
        assert!(count as usize * 4 == self.cues.len(), "an offset per wave");
        count
    }

    /// The instruments, in file order.
    pub fn instruments(&self) -> impl Iterator<Item = (Patch, Chunk<'a>)> + 'a {
        let walk = self.instruments.children().filter(|c| c.is_list(b"ins "));
        assert!(self.instruments.is_list(b"lins"), "the instrument list");
        assert!(self.cues.len() % 4 == 0, "whole offsets");
        walk.take(usize::from(INSTRUMENTS_MAX)).filter_map(|c| {
            let header = c.find(b"insh")?;
            let bank = u32_at(header.body, 4)?;
            let program = u32_at(header.body, 8)?;
            Some((Patch::of_locale(bank, program), c))
        })
    }

    /// The position of the instrument `patch` names, if the collection has it.
    pub fn find(&self, patch: Patch) -> Option<u16> {
        let found = self.instruments().position(|(p, _)| p == patch);
        assert!(found.is_none_or(|f| f < usize::from(INSTRUMENTS_MAX)), "a walked instrument");
        assert!(patch.program < 128, "a seven-bit program");
        found.and_then(|f| u16::try_from(f).ok())
    }

    /// Instrument `instrument`'s region for `key` and `velocity`, if one covers them.
    pub fn region(&self, instrument: u16, key: u8, velocity: u8) -> Option<Region> {
        assert!(key < 128 && velocity < 128, "MIDI values");
        let (_, chunk) = self.instruments().nth(usize::from(instrument))?;
        let mut articulation = DEFAULT_ARTICULATION;
        if let Some(art) = chunk.list(b"lart").and_then(|l| l.find(b"art1")) {
            articulation.apply(art.body);
        }
        let regions = chunk.list(b"lrgn")?;
        let found = regions.children().take(REGIONS_MAX as usize).find(|r| {
            let header = r.find(b"rgnh").map_or(&[][..], |h| h.body);
            let keys = (u16_at(header, 0).unwrap_or(1), u16_at(header, 2).unwrap_or(0));
            let velocities = (u16_at(header, 4).unwrap_or(0), u16_at(header, 6).unwrap_or(127));
            let velocities = if velocities.1 == 0 { (0, 127) } else { velocities };
            r.is_list(b"rgn ")
                && (keys.0..=keys.1).contains(&u16::from(key))
                && (velocities.0..=velocities.1).contains(&u16::from(velocity))
        })?;
        let header = found.find(b"rgnh")?;
        let link = found.find(b"wlnk")?;
        let wave = u32_at(link.body, 8)?;
        if let Some(art) = found.list(b"lart").and_then(|l| l.find(b"art1")) {
            articulation = DEFAULT_ARTICULATION;
            articulation.apply(art.body);
        }
        let own = found.find(b"wsmp").and_then(|w| Sample::parse(w.body));
        let sample = own.or_else(|| self.wave(wave).and_then(|w| w.sample))?;
        let group = u16_at(header.body, 10).unwrap_or(0);
        assert!(wave < self.waves() || self.waves() == 0, "a wave of the pool");
        assert!(sample.unity < 128, "a MIDI key");
        Some(Region { wave, sample, group, articulation })
    }

    /// Wave `index` of the pool, if it is PCM at 8 or 16 bits, mono.
    pub fn wave(&self, index: u32) -> Option<Wave<'a>> {
        let offset = u32_at(self.cues, index as usize * 4)? as usize;
        let wave = crate::riff::Chunks::new(self.pool.get(offset..)?).next()?;
        if !wave.is_list(b"wave") {
            return None;
        }
        let format = wave.find(b"fmt ")?;
        let (kind, channels) = (u16_at(format.body, 0)?, u16_at(format.body, 2)?);
        let (rate, bits) = (u32_at(format.body, 4)?, u16_at(format.body, 14)?);
        if kind != 1 || channels != 1 || !(bits == 8 || bits == 16) || rate == 0 {
            return None;
        }
        let data = wave.find(b"data")?.body;
        let data = &data[..data.len() / usize::from(bits / 8) * usize::from(bits / 8)];
        let sample = wave.find(b"wsmp").and_then(|w| Sample::parse(w.body));
        assert!(data.len() % usize::from(bits / 8) == 0, "whole frames");
        assert!(rate > 0, "a rate");
        Some(Wave { rate, bits, data, sample })
    }
}

#[cfg(test)]
mod tests {
    use super::{Articulation, DEFAULT_ARTICULATION, Patch};

    /// A band's patch and a DLS locale name the same instrument when their halves agree; an
    /// articulation takes the blocks it knows and leaves the rest at the defaults.
    #[test]
    fn patches_and_articulation() {
        let band = Patch::of_band(0x0001_0502);
        assert_eq!(band, Patch { msb: 1, lsb: 5, program: 2, drum: false });
        assert_eq!(Patch::of_locale(0x105, 2), band, "the same instrument");
        assert!(Patch::of_band(0x8001_030a).drum && Patch::of_locale(0x8000_0103, 10).drum);
        let mut art: Articulation = DEFAULT_ARTICULATION;
        let mut blocks = [0u8; 8 + 24];
        blocks[0] = 8;
        blocks[4] = 2;
        blocks[8 + 4..8 + 6].copy_from_slice(&0x0209u16.to_le_bytes());
        blocks[8 + 8..8 + 12].copy_from_slice(&123i32.to_le_bytes());
        blocks[20 + 4..20 + 6].copy_from_slice(&0x0999u16.to_le_bytes());
        art.apply(&blocks);
        assert_eq!(art.release, 123, "the release is set");
        assert_eq!(art.attack, DEFAULT_ARTICULATION.attack, "the rest keep their defaults");
    }
}
