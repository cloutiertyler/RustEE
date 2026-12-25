//! Which of a unit class's sounds an event plays (`notes/sound.md` 5). A class names six
//! `dbobjects` sounds, which `EEUnitClassUpgrade::InitializeFromClass` (00627942) installs in
//! the per-player stats record:
//!
//! - `sound_0` (stats `+0x6c`): made, when the local player's unit is created or its building
//!   finished, at the sound's own volume, unplaced **[sure]**;
//! - `sound_1`, `sound_2` (`+0x74`, `+0x78`): the acknowledgement of an order, the two taken in
//!   turn **[likely]**;
//! - `sound_3`, `sound_4` (`+0x7c`, `+0x80`): selection, the two taken in turn **[likely]**;
//! - `sound_5` (`+0x70`): death, placed at the unit **[sure]**.
//!
//! The turns are one toggle per pair for the whole game (`FUN_006278b7`, `FUN_006278dc`), not
//! per class: it flips at every ask, whether or not the class has a sound there **[sure]**.

/// A class's sounds by role, as `dbsounds` positions.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ClassSounds {
    pub made: Option<u16>,
    pub acknowledge: [Option<u16>; 2],
    pub select: [Option<u16>; 2],
    pub died: Option<u16>,
}

impl ClassSounds {
    /// From a class's six `dbobjects` sound fields in record order (negative is none).
    pub fn from_fields(fields: [i32; 6]) -> ClassSounds {
        let at = |i: usize| u16::try_from(fields[i]).ok().filter(|s| *s != crate::NO_SOUND);
        let sounds = ClassSounds {
            made: at(0),
            acknowledge: [at(1), at(2)],
            select: [at(3), at(4)],
            died: at(5),
        };
        assert_eq!(sounds.made.is_some(), fields[0] >= 0 && fields[0] < 0xffff, "made kept");
        assert_eq!(sounds.died.is_some(), fields[5] >= 0 && fields[5] < 0xffff, "died kept");
        sounds
    }
}

/// The two game-wide toggles that alternate each pair.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Turns {
    acknowledge: u8,
    select: u8,
}

/// Takes the pair's sound at `turn` and flips the turn.
fn take(pair: &[Option<u16>; 2], turn: &mut u8) -> Option<u16> {
    assert!(*turn < 2, "a turn names one of two");
    let taken = pair[usize::from(*turn)];
    *turn = turn.wrapping_sub(1) & 1;
    assert!(*turn < 2, "still one of two");
    taken
}

impl Turns {
    /// The acknowledgement an order to a unit of `sounds` plays.
    pub fn acknowledge(&mut self, sounds: &ClassSounds) -> Option<u16> {
        let before = self.acknowledge;
        let taken = take(&sounds.acknowledge, &mut self.acknowledge);
        assert_ne!(before, self.acknowledge, "the turn flips");
        assert_eq!(self.acknowledge, before ^ 1, "between the two");
        taken
    }

    /// The sound selecting a unit of `sounds` plays.
    pub fn select(&mut self, sounds: &ClassSounds) -> Option<u16> {
        let before = self.select;
        let taken = take(&sounds.select, &mut self.select);
        assert_ne!(before, self.select, "the turn flips");
        assert_eq!(self.select, before ^ 1, "between the two");
        taken
    }
}

/// The repeat guard on acknowledgements (`EEPlayer::virtual_35`, 00558f45): orders to the same
/// leading unit within `delay` milliseconds of the last acknowledgement stay quiet **[sure]**.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Throttle {
    leader: Option<u32>,
    at: u32,
}

impl Throttle {
    /// Whether an order to `leader` at `now` is acknowledged; records it when it is.
    pub fn allow(&mut self, leader: u32, now: u32, delay: u32) -> bool {
        if self.leader == Some(leader) && now.wrapping_sub(self.at) <= delay {
            assert_eq!(self.leader, Some(leader), "the same leader");
            return false;
        }
        self.leader = Some(leader);
        self.at = now;
        assert_eq!(self.leader, Some(leader), "the leader is remembered");
        assert_eq!(self.at, now, "and when");
        true
    }
}

#[cfg(test)]
mod tests {
    use super::{ClassSounds, Throttle, Turns};

    /// The roles come from the six fields in order; each pair alternates game-wide, flipping
    /// even for a class without the sound; repeated orders to one leader are acknowledged once
    /// per delay, a new leader at once.
    #[test]
    fn roles_turns_and_throttle() {
        let rider = ClassSounds::from_fields([10, 11, 12, 13, 14, 15]);
        let mute = ClassSounds::from_fields([-1; 6]);
        assert_eq!((rider.made, rider.died), (Some(10), Some(15)), "made and died");
        assert_eq!(mute, ClassSounds::default(), "no sounds");
        let mut turns = Turns::default();
        let heard = [
            turns.acknowledge(&rider),
            turns.acknowledge(&rider),
            turns.acknowledge(&mute),
            turns.acknowledge(&rider),
        ];
        assert_eq!(heard, [Some(11), Some(12), None, Some(12)], "the mute class used a turn");
        assert_eq!([turns.select(&rider), turns.select(&rider)], [Some(13), Some(14)]);
        let mut throttle = Throttle::default();
        let asks = [(7, 0), (7, 500), (8, 600), (8, 1500), (8, 1700)];
        let allowed = asks.map(|(leader, now)| throttle.allow(leader, now, 1000));
        assert_eq!(allowed, [true, false, true, false, true], "once per delay per leader");
    }
}
