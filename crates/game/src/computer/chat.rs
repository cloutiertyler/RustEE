//! What computer players say to a person (`EECPPlayerInteractionManager`, `player + 0xb9c`;
//! `notes/computer_players.md` 5.7), read in the decompilation of `FUN_00484eb3` and
//! `FUN_00484fd8`.
//!
//! A manager asks to say a message, a `Language.dll` string base: the answers to an attack
//! (0x3048, 0x302a, 0x300c, 0x3070), the wonder lines (12000, 0x2f44) and the attack-player key
//! (0x30d4). The original says it only on the machine where the person it answers is the local
//! person, so what it says, and the manager's state that picks the words, belong to that
//! person's view: the world notes the request ([`crate::alerts::ComputerLine`], never saved or
//! hashed) and the view runs an [`Interaction`] per computer player. No draw is made: the words
//! are picked by the game time.
//!
//! **The pick** (`FUN_00484eb3`): a message still cooling down (its entry in the map at `+0x08`
//! with a time not yet passed) is not said. Otherwise its category (12000 is 1; 0x2f44 and 0x2fa8
//! are 2; 0x302a, 0x300c and 0x3048 are 3; 0x3070 is 4; 0x30d4 is 5; any other 0) picks the
//! last line of ten said for it (the vector at `+0x14`, eight entries of -1 from the constructor
//! 00484e25); the line is `(now + seed) % 10`, one on when it is the last, and becomes the last.
//! The seed (`+0x24`) is the player's index modulo ten (`player + 0xca0`, set by the loader
//! 00431697 and the first think 0043d8ed). The string `message + line` is loaded; when it has
//! words, `FUN_00484fd8` posts it on the chat log under the player (`AddChatLogEntry` 00661e91
//! with the asked duration) and the message cools down for five seconds.

use crate::alerts::ComputerLine;
use crate::world::{PLAYER_COUNT_MAX, World};

/// The answers to an attack (`RespondToAttack` 0047111d): sub-groups sent by water (their
/// kind 1 or 6), by air (2 or 5), by land (any other), and none sent.
pub const SENT_BY_SEA: u16 = 0x3048;
pub const SENT_BY_AIR: u16 = 0x302a;
pub const SENT_BY_LAND: u16 = 0x300c;
pub const NONE_SENT: u16 = 0x3070;
/// The viewer of a line every person sees (the attack-player key's 0x30d4, whose send tests
/// no person): not a player slot.
pub const EVERYONE: u8 = u8::MAX;
/// How long a line shows (15000 ms, pushed by every caller).
pub const ANSWER_MS: u32 = 15_000;
/// How long a said message waits before it may be said again (`FUN_00484fd8`: now + 5000).
pub const COOLDOWN_MS: u32 = 5000;
/// The categories the last lines are kept for (the vector's eight entries).
const CATEGORIES: usize = 8;
/// Messages one manager keeps cooling down at once (port-only bound: the original's map grows,
/// and only seven messages are ever said).
const COOLING_MAX: usize = 8;
/// Lines each message has (`% 10`).
const LINES: u32 = 10;

/// One computer player's interaction manager, as the view keeps it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Interaction {
    seed: u32,
    last: [Option<u8>; CATEGORIES],
    cooling: [(u16, u32); COOLING_MAX],
    cooling_count: u8,
}

impl Interaction {
    /// The manager of the player in slot `player` (the constructor 00484e25, and the think's
    /// first pass setting the seed).
    pub fn new(player: u8) -> Interaction {
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player slot");
        let interaction = Interaction {
            seed: u32::from(player) % LINES,
            last: [None; CATEGORIES],
            cooling: [(0, 0); COOLING_MAX],
            cooling_count: 0,
        };
        assert!(interaction.seed < LINES, "a line of ten");
        interaction
    }

    /// The category whose last line `message` takes.
    fn category(message: u16) -> usize {
        let category = match message {
            12000 => 1,
            0x2f44 | 0x2fa8 => 2,
            SENT_BY_AIR | SENT_BY_LAND | SENT_BY_SEA => 3,
            NONE_SENT => 4,
            0x30d4 => 5,
            _ => 0,
        };
        assert!(category < CATEGORIES, "a kept category");
        assert!(category != 3 || message >= SENT_BY_LAND, "the answers");
        category
    }

    /// The string `message` is said with at `now_ms`, picking its line; `None` while it cools
    /// down. The caller loads the string and, when it has words, says it ([`Interaction::said`]).
    pub fn line(&mut self, message: u16, now_ms: u32) -> Option<u32> {
        let count = usize::from(self.cooling_count);
        let cooling = self.cooling[..count].iter().find(|(m, _)| *m == message);
        if cooling.is_some_and(|(_, until)| now_ms <= *until) {
            return None;
        }
        let category = Self::category(message);
        let mut line = now_ms.wrapping_add(self.seed) % LINES;
        if self.last[category] == Some(u8::try_from(line).expect("under ten")) {
            line = (line + 1) % LINES;
        }
        self.last[category] = Some(u8::try_from(line).expect("under ten"));
        assert!(line < LINES, "a line of ten");
        assert!(self.last[category].is_some(), "the last line kept");
        Some(u32::from(message) + line)
    }

    /// `message` was said at `now_ms`: it cools down for five seconds.
    pub fn said(&mut self, message: u16, now_ms: u32) {
        let until = now_ms.saturating_add(COOLDOWN_MS);
        let count = usize::from(self.cooling_count);
        match self.cooling[..count].iter().position(|(m, _)| *m == message) {
            Some(at) => self.cooling[at].1 = until,
            None => {
                crate::room::place("messages said", count, COOLING_MAX);
                self.cooling[count] = (message, until);
                self.cooling_count += 1;
            }
        }
        assert!(usize::from(self.cooling_count) <= COOLING_MAX, "bounded");
        assert!(until >= now_ms, "a wait ahead");
    }
}

impl World<'_> {
    /// Computer player `speaker` asks to say `message` to `viewer` for `duration_ms`: noted for
    /// that person's view.
    pub(crate) fn say_to(&mut self, speaker: u8, viewer: u8, message: u16, duration_ms: u32) {
        assert!(usize::from(speaker) < PLAYER_COUNT_MAX, "a player slot");
        assert!(usize::from(viewer) < PLAYER_COUNT_MAX || viewer == EVERYONE, "a player slot");
        let (tick, at_ms) = (self.tick(), self.now_milliseconds());
        let line = ComputerLine { tick, at_ms, speaker, viewer, message, duration_ms };
        self.alerts.push_computer_line(line);
    }
}

#[cfg(test)]
mod tests {
    use super::{Interaction, NONE_SENT, SENT_BY_LAND, SENT_BY_SEA};

    /// The pick of `FUN_00484eb3` for player 3 (seed 3): at 1004 ms the line is (1004 + 3) % 10
    /// = 7; said, the message cools down until 6004 ms, so asked again at 6004 it is not said and
    /// at 6005 it is, line (6005 + 3) % 10 = 8. Another message of the same category asked at a
    /// time whose line is the last moves one on; a message of another category does not.
    #[test]
    fn lines_follow_the_clock_and_cool_down() {
        let mut interaction = Interaction::new(3);
        assert_eq!(interaction.line(SENT_BY_SEA, 1004), Some(u32::from(SENT_BY_SEA) + 7));
        interaction.said(SENT_BY_SEA, 1004);
        assert_eq!(interaction.line(SENT_BY_SEA, 6004), None, "cooling down");
        assert_eq!(interaction.line(SENT_BY_SEA, 6005), Some(u32::from(SENT_BY_SEA) + 8));
        let land = interaction.line(SENT_BY_LAND, 7005);
        assert_eq!(land, Some(u32::from(SENT_BY_LAND) + 9), "the last line moves one on");
        let none = interaction.line(NONE_SENT, 7005);
        assert_eq!(none, Some(u32::from(NONE_SENT) + 8), "another category's own last");
    }

    /// Seeded asks over the seven messages a manager says, against a plain model of
    /// `FUN_00484eb3` and `FUN_00484fd8`: a message said cools down until five seconds later
    /// (asking at exactly that time is still too early), the line is `(now + seed) % 10` one
    /// on when it repeats the last of its category, a category's last is shared by its
    /// messages (the wonder lines 0x2f44 and 0x2fa8; the three answers), and a line is never the
    /// last of its category.
    #[test]
    fn seeded_asks_follow_the_cooldown_and_the_last_line() {
        let messages = [12000u16, 0x2f44, 0x2fa8, 0x302a, 0x300c, 0x3048, 0x3070, 0x30d4];
        let category = |m: u16| match m {
            12000 => 1,
            0x2f44 | 0x2fa8 => 2,
            0x302a | 0x300c | 0x3048 => 3,
            0x3070 => 4,
            _ => 5,
        };
        for seed in 0..12u64 {
            let mut rng = crate::seeded::Seeded::new(seed + 800);
            let player = (seed % 7) as u8;
            let mut interaction = Interaction::new(player);
            let mut last = [None::<u32>; 8];
            let mut until = [None::<u32>; 8];
            let mut now = 1000u32;
            for step in 0..200 {
                now += rng.below(4000);
                let index = rng.below(8) as usize;
                let message = messages[index];
                let asked = interaction.line(message, now);
                if until[index].is_some_and(|u| now <= u) {
                    assert_eq!(asked, None, "seed {seed} step {step}: cooling down");
                    continue;
                }
                let mut line = (now + u32::from(player)) % 10;
                if last[category(message)] == Some(line) {
                    line = (line + 1) % 10;
                }
                last[category(message)] = Some(line);
                assert_eq!(asked, Some(u32::from(message) + line), "seed {seed} step {step}");
                if rng.below(3) != 0 {
                    interaction.said(message, now);
                    until[index] = Some(now + 5000);
                }
            }
        }
    }
}
