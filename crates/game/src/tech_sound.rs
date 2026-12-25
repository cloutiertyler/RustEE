//! A tech's sound (`TechEffectPlaySound` 005baebf, effect kind 11; `notes/economy.md` 5): as
//! the effect runs, the sound at the effect's `dbsounds` position (`+0x30`, looked up in the
//! sound list by `FUN_00405a58`) plays at full volume, unpanned (`FUN_004d4a51`), on every peer
//! and whoever researched the tech. A position past the list or with no sound plays nothing
//! (the effect then answers 9, which no caller reads). The world only records the positions;
//! the interface owns the list and plays them (`World::take_tech_sounds`). The retail data has
//! no effect of this kind.

use crate::world::World;

/// The effect kind that plays a sound.
pub(crate) const EFFECT_PLAY_SOUND: i32 = 11;
/// Sounds kept between two of the interface's frames, at most; more in that time are not
/// heard **[port: the original plays each as its effect runs]**.
pub const OUTBOX_MAX: usize = 16;

/// The sounds the effects asked for since the interface last took them, in their order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Outbox {
    positions: [u16; OUTBOX_MAX],
    count: u8,
}

impl Outbox {
    /// The `dbsounds` positions, oldest first.
    pub fn positions(&self) -> &[u16] {
        let count = usize::from(self.count);
        assert!(count <= OUTBOX_MAX, "a bounded outbox");
        &self.positions[..count]
    }

    /// Records the sound at `sound`, a `dbsounds` position; a negative one (-1, none), which
    /// `FUN_00405a58` reads as past the list, or one beyond every list the data can hold,
    /// records nothing.
    pub(crate) fn push(&mut self, sound: i32) {
        let Ok(position) = u16::try_from(sound) else { return };
        let count = usize::from(self.count);
        assert!(count <= OUTBOX_MAX, "a bounded outbox");
        if count < OUTBOX_MAX {
            self.positions[count] = position;
            self.count += 1;
        }
        assert!(usize::from(self.count) <= OUTBOX_MAX, "still bounded");
    }
}

impl World<'_> {
    /// The sounds kind-11 effects played since the interface last asked, emptied.
    pub fn take_tech_sounds(&mut self) -> Outbox {
        let taken = core::mem::take(&mut self.tech_sounds);
        assert_eq!(self.tech_sounds.count, 0, "taken");
        assert!(usize::from(taken.count) <= OUTBOX_MAX, "a bounded outbox");
        taken
    }
}

#[cfg(test)]
mod tests {
    use super::{OUTBOX_MAX, Outbox};

    /// Positions are kept in order; none (-1) and one no list can hold are not, and past the
    /// outbox's size the rest are dropped.
    #[test]
    fn the_outbox_keeps_real_positions_in_order() {
        let mut outbox = Outbox::default();
        outbox.push(262);
        outbox.push(-1);
        outbox.push(70_000);
        outbox.push(929);
        assert_eq!(outbox.positions(), &[262, 929]);
        for _ in 0..OUTBOX_MAX {
            outbox.push(5);
        }
        assert_eq!(outbox.positions().len(), OUTBOX_MAX, "bounded");
        assert_eq!(outbox.positions()[..2], [262, 929], "the first kept");
    }
}
