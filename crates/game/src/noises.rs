//! Sounds the rules make, kept for the view (`notes/sound.md` 5 and 8.2): where the original's
//! unit actions and player events call the sound manager, the simulation notes the `dbsounds`
//! record and the point, and the app plays it. Nothing here is saved, hashed or read back by
//! the simulation: it is a ring like [`crate::alerts`], one more thing the view watches.
//!
//! A **placed** noise is a sound the original plays at a unit through its class's placement
//! (`EEUnitClass::GetSoundParameters` 0061e737, slot 0x2c, then `EESoundObject::PlayWithParameters`
//! 004d4a69): the gate's door (`EEUCGate::EnterAction` 006031b9, record 0x1e1, as it enters
//! Opening or Closing), a holder a unit enters (`EEUGLoadGarrison::TryLoadUnit` 00614484,
//! record 0x86; `EEUGLoadTransport::TryLoadUnit` 00614a6e, record 0x183) and a transport that
//! has set its passengers down (`UnloadAtPoint_006160b2`, record 0x184, when its occupant count
//! changed). An **announced** noise is a player event the local player hears
//! (`EEPPlayerEventList::Announce` 0055f14c): an attack's 0x18d and a flare's 8, each unplaced
//! at full volume, unless the last announcement's voice still plays; the alert's 0x86 is kept
//! with the alerts (`crate::alerts`).

/// The noises kept: more than a frame's worth of ticks can raise.
pub const NOISES_MAX: usize = 32;

/// The record a gate's door plays as it opens or closes (`FUN_006031b9`: `FUN_00405a58(0x1e1)`).
pub const GATE: u16 = 0x1e1;
/// The record a garrison plays as a unit enters it (`FUN_00614484`: 0x86).
pub const GARRISONED: u16 = 0x86;
/// The record a transport plays as a unit boards it (`FUN_00614a6e`: 0x183).
pub const BOARDED: u16 = 0x183;
/// The record a transport plays after setting passengers down (`FUN_006160b2`: 0x184).
pub const UNLOADED: u16 = 0x184;
/// The record an announced attack plays (`EEPPlayerEventList::LoadSounds` 0055f0ce, `+0x30`).
pub const ATTACK: u16 = 0x18d;
/// The record an announced flare plays (`LoadSounds`, `+0x2c`).
pub const FLARE: u16 = 8;

/// How a noise is heard.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Hearing {
    /// At a point, placed by the viewer's camera and fog like any unit's sound.
    #[default]
    Placed,
    /// By one player alone, unplaced, as the event list announces it.
    Announced,
}

/// One noise: the tick, its record, how it is heard, the player it is for (announced ones) and
/// the point (placed ones), as the bits of two floats so that the ring can be compared.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Noise {
    pub tick: u32,
    pub record: u16,
    pub hearing: Hearing,
    pub player: u8,
    at_bits: (u32, u32),
}

impl Noise {
    /// The point a placed noise is made at, in tiles.
    pub fn at(&self) -> (f32, f32) {
        (f32::from_bits(self.at_bits.0), f32::from_bits(self.at_bits.1))
    }
}

/// The last [`NOISES_MAX`] noises, oldest overwritten first, and how many were ever made, so the
/// view can tell the new ones.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Noises {
    ring: [Noise; NOISES_MAX],
    count: u32,
}

impl Noises {
    /// How many noises were made since the world began.
    pub fn made(&self) -> u32 {
        self.count
    }

    /// The noises made after the first `seen` (as [`Noises::made`] counted them), oldest first;
    /// those overwritten since are lost.
    pub fn since(&self, seen: u32) -> impl Iterator<Item = &Noise> {
        let ring = u32::try_from(NOISES_MAX).expect("small");
        let first = seen.min(self.count).max(self.count.saturating_sub(ring));
        assert!(self.count - first <= ring, "a bounded ring");
        (first..self.count).map(move |n| &self.ring[crate::map::index(n % ring)])
    }

    /// Keeps `noise`, overwriting the oldest when the ring is full.
    pub(crate) fn push(&mut self, noise: Noise) {
        let ring = u32::try_from(NOISES_MAX).expect("small");
        let at = crate::map::index(self.count % ring);
        self.ring[at] = noise;
        self.count = self.count.wrapping_add(1);
        assert_eq!(self.ring[at], noise, "kept");
        assert!(self.since(0).count() <= NOISES_MAX, "a bounded ring");
    }

    /// A placed noise of `record` at `at`, made on `tick`.
    pub(crate) fn place(&mut self, tick: u32, record: u16, at: (f32, f32)) {
        assert!(at.0.is_finite() && at.1.is_finite(), "a point on the map");
        let at_bits = (at.0.to_bits(), at.1.to_bits());
        self.push(Noise { tick, record, hearing: Hearing::Placed, player: 0, at_bits });
    }

    /// An announcement of `record` for `player`, made on `tick`, of an event at tile `at`, which
    /// the minimap flashes at as floats (`FlashMiniMapAt_0055f255`: `(float)` of the event's
    /// `+4`, `+8`).
    pub(crate) fn announce(&mut self, tick: u32, record: u16, player: u8, at: (i32, i32)) {
        assert!(record == ATTACK || record == FLARE, "an event's own sound");
        #[allow(clippy::cast_precision_loss, reason = "the original's int to float")]
        let at = (at.0 as f32, at.1 as f32);
        let at_bits = (at.0.to_bits(), at.1.to_bits());
        self.push(Noise { tick, record, hearing: Hearing::Announced, player, at_bits });
        assert!(at.0.is_finite() && at.1.is_finite(), "a point");
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;

    /// The ring keeps the last noises, tells the view those after a count it has seen, and keeps
    /// a placed noise's point and an announcement's player.
    #[test]
    fn the_view_reads_the_noises_it_has_not_seen() {
        let mut noises = Noises::default();
        noises.place(1, GATE, (3.5, 4.25));
        noises.announce(2, ATTACK, 3, (7, 9));
        noises.place(3, UNLOADED, (0.0, 1.0));
        assert_eq!(noises.made(), 3);
        let first = noises.since(0).next().copied().expect("one");
        assert_eq!((first.record, first.at(), first.hearing), (GATE, (3.5, 4.25), Hearing::Placed));
        let heard: std::vec::Vec<(u16, u8)> =
            noises.since(1).map(|n| (n.record, n.player)).collect();
        assert_eq!(heard, [(ATTACK, 3), (UNLOADED, 0)], "the two after the first");
        assert_eq!(noises.since(1).next().map(Noise::at), Some((7.0, 9.0)), "the event's tile");
        assert_eq!(noises.since(3).count(), 0, "all seen");
        assert_eq!(noises.since(99).count(), 0, "more seen than made");
        for tick in 4..50 {
            noises.place(tick, GATE, (0.0, 0.0));
        }
        assert_eq!(noises.since(0).count(), NOISES_MAX, "the oldest are lost");
        assert_eq!(
            noises.since(0).next().map(|n| n.tick),
            Some(50 - u32::try_from(NOISES_MAX).unwrap())
        );
    }
}
