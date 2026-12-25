//! Who hears an in-game chat line, as the original decides it (`notes/network_messages.md`
//! 3.4): each player's chat type and custom recipients, set by their own lockstep messages,
//! and the test every peer runs on each line it receives.
//!
//! A player's chat type (`EEPlayer+0x9e0`) is set by select player chat type (0xa1, `Execute`
//! 004bcc9f): 0 everyone, 1 allies, 2 enemies, 3 the custom recipients. The custom recipients
//! are one flag per player (`+0xb2c + index`), each set by select custom player for chat (0xa2,
//! `Execute` 004bca48: the word at 5 is the player index, the byte at 9 the flag). Both apply
//! only when the sender is a player (`FindPlayerByNumber`). Every flag starts at 1
//! (`EEPlayer::InitializeState` 00557182, from the player's constructors only), so a player
//! who picks the custom type without touching the boxes still reaches everyone; a scenario or
//! saved game then reads each player's flags from the byte after each stance (`EEPlayer::Load`
//! step 11, 005578cd), and nothing else resets them. The diplomacy form ticks its boxes from
//! the flags and its OK sends 0xa2 only for a box that differs from its flag
//! (`EEUIEDSOKButton::ProcessEvent` 005c5995), so the default decides which messages a peer
//! sends, and with them the input count the lockstep checksum adds (`notes/parity.md` 1).
//!
//! In-game chat (0x7d, `Execute` 004b78c7) shows a line on the receiving peer when the speaker
//! is the local player, or the speaker is in the game (its number byte `+0x464` not 0xff) and
//! its chat type reaches the local player: everyone; allies, and the speaker's stance toward
//! the listener (`+0x9e4[index]`) is not hostile; enemies, and it is; custom, and the flag for
//! the listener is set. In every case a speaker who is out of the game (`+0x467`, conquered or
//! resigned) is heard only by listeners who are out too. The line is prefixed by the speaker's
//! channel (`Language.dll` 0x1c06 everyone, 0x1c03 allies, 0x1c04 enemies, 0x1c05 custom; none
//! for any other type) and, when the speaker is out, by 0x1c22.

/// The players chat state is kept for: the world's slot and sixteen players.
pub const PLAYERS: usize = 17;
/// Select player chat type and select custom player for chat.
pub const SELECT_CHAT_TYPE: u8 = 0xa1;
pub const SELECT_CUSTOM_PLAYER: u8 = 0xa2;
/// The chat types.
pub const EVERYONE: u32 = 0;
pub const ALLIES: u32 = 1;
pub const ENEMIES: u32 = 2;
pub const CUSTOM: u32 = 3;
/// The prefixes' string resources: each chat type's, and the one for a speaker who is out.
pub const PREFIXES: [u16; 4] = [0x1c06, 0x1c03, 0x1c04, 0x1c05];
pub const OUT_PREFIX: u16 = 0x1c22;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// Shorter than its layout.
    Truncated,
}

/// Each player's chat type and custom recipients.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Channels {
    kinds: [u32; PLAYERS],
    custom: [[bool; PLAYERS]; PLAYERS],
}

/// Every slot's flag set: the custom recipients `EEPlayer::InitializeState` (00557182) gives.
pub const CUSTOM_ALL: u32 = (1 << PLAYERS) - 1;

impl Default for Channels {
    /// Every player speaking to everyone, with every player a custom recipient.
    fn default() -> Channels {
        let channels = Channels { kinds: [EVERYONE; PLAYERS], custom: [[true; PLAYERS]; PLAYERS] };
        assert!(channels.kinds.iter().all(|k| *k == EVERYONE), "everyone at first");
        assert!(channels.custom.iter().flatten().all(|f| *f), "every recipient at first");
        channels
    }
}

/// What the receiving peer knows of the speaker and itself for one line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Line {
    /// The speaker's and the listener's player indexes.
    pub speaker: u8,
    pub listener: u8,
    /// The speaker's number byte is not 0xff: it plays in this game.
    pub speaker_in_game: bool,
    /// The speaker's stance toward the listener is hostile.
    pub hostile: bool,
    /// Out of the game (conquered or resigned).
    pub speaker_out: bool,
    pub listener_out: bool,
}

/// A line the listener sees: the channel's prefix, if the type has one, and whether the
/// speaker-is-out prefix follows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Heard {
    pub prefix: Option<u16>,
    pub out: bool,
}

/// A little-endian word at `at`.
fn word(message: &[u8], at: usize) -> Result<u32, Error> {
    let bytes = message.get(at..at + 4).ok_or(Error::Truncated)?;
    assert_eq!(bytes.len(), 4, "a whole word");
    assert!(at >= 5, "after the header");
    Ok(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}

impl Channels {
    /// A player's chat type, as set (any word is kept).
    pub fn kind(&self, player: u8) -> u32 {
        let index = usize::from(player).min(PLAYERS - 1);
        assert!(index < PLAYERS, "a player kept");
        assert!(usize::from(player) < PLAYERS || index == PLAYERS - 1, "past the last reads it");
        self.kinds[index]
    }

    /// Applies a chat-type or custom-recipient message from player `speaker` (the sender's
    /// player, none when it is not one); false when `message` is neither.
    pub fn apply(&mut self, speaker: Option<u8>, message: &[u8]) -> Result<bool, Error> {
        let kind = *message.get(1).ok_or(Error::Truncated)?;
        if kind != SELECT_CHAT_TYPE && kind != SELECT_CUSTOM_PLAYER {
            return Ok(false);
        }
        let Some(index) = speaker.map(usize::from).filter(|i| *i < PLAYERS) else {
            return Ok(true);
        };
        if kind == SELECT_CHAT_TYPE {
            self.kinds[index] = word(message, 5)?;
        } else {
            let flag = *message.get(9).ok_or(Error::Truncated)? != 0;
            // The original writes the byte wherever the index points; past the players it is
            // ignored here.
            if let Some(target) = usize::try_from(word(message, 5)?).ok().filter(|t| *t < PLAYERS) {
                self.custom[index][target] = flag;
            }
        }
        assert!(index < PLAYERS, "a kept player");
        assert!(kind == SELECT_CHAT_TYPE || message.len() >= 10, "the custom flag read");
        Ok(true)
    }

    /// Sets `player`'s chat type and its custom recipients (`custom`, a bit each by player) at
    /// once, as a select player chat type and one select custom player for chat per player
    /// would (the port's chat audience, `wire::KIND_CHAT_TYPE`). A player past the table is
    /// ignored.
    pub fn set(&mut self, player: u8, kind: u32, custom: u32) {
        let index = usize::from(player);
        if index >= PLAYERS {
            return;
        }
        self.kinds[index] = kind;
        for (target, flag) in self.custom[index].iter_mut().enumerate() {
            *flag = target < 32 && custom & (1 << target) != 0;
        }
        assert_eq!(self.kinds[index], kind, "the type set");
        assert!(index < PLAYERS, "a kept player");
    }

    /// Sets `player`'s custom recipients (a bit each by player) as a file holds them
    /// (`EEPlayer::Load` step 11), its chat type unchanged. A player past the table is ignored.
    pub fn load_custom(&mut self, player: u8, custom: u32) {
        let index = usize::from(player);
        if index >= PLAYERS {
            return;
        }
        let kind = self.kinds[index];
        for (target, flag) in self.custom[index].iter_mut().enumerate() {
            *flag = custom & (1 << target) != 0;
        }
        assert_eq!(self.kinds[index], kind, "the type kept");
        assert_eq!(self.custom_of(player), custom & CUSTOM_ALL, "the flags set");
    }

    /// `player`'s custom recipients, a bit each by player (none past the table).
    pub fn custom_of(&self, player: u8) -> u32 {
        let Some(flags) = self.custom.get(usize::from(player)) else {
            return 0;
        };
        let custom = (0u32..).zip(flags).filter(|(_, f)| **f).fold(0, |c, (t, _)| c | 1 << t);
        assert!(custom & !CUSTOM_ALL == 0, "a bit per kept player");
        custom
    }

    /// Whether `line` shows on the listener's peer, and with which prefixes
    /// (`EEMInGameChat::Execute` 004b78c7).
    pub fn hears(&self, line: &Line) -> Option<Heard> {
        let speaker = usize::from(line.speaker).min(PLAYERS - 1);
        let listener = usize::from(line.listener).min(PLAYERS - 1);
        let kind = self.kinds[speaker];
        let reached = match kind {
            EVERYONE => true,
            ALLIES => !line.hostile,
            ENEMIES => line.hostile,
            CUSTOM => self.custom[speaker][listener],
            _ => false,
        };
        let own = line.speaker == line.listener;
        if !(own || (line.speaker_in_game && reached)) {
            return None;
        }
        if line.speaker_out && !line.listener_out {
            return None;
        }
        let prefix = usize::try_from(kind).ok().and_then(|k| PREFIXES.get(k)).copied();
        let heard = Heard { prefix, out: line.speaker_out };
        assert!(own || line.speaker_in_game, "heard from a player in the game");
        assert!(!line.speaker_out || line.listener_out, "the out are heard by the out");
        assert_eq!(heard.prefix.is_some(), kind <= CUSTOM, "a prefix for the four types");
        Some(heard)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(speaker: u8, listener: u8, hostile: bool) -> Line {
        let (speaker_in_game, speaker_out, listener_out) = (true, false, false);
        Line { speaker, listener, speaker_in_game, hostile, speaker_out, listener_out }
    }

    /// Each chat type reaches whom 004b78c7 lets it: everyone; allies only the listeners the
    /// speaker is not hostile to; enemies only those it is; custom only the flagged. The
    /// speaker always hears itself.
    #[test]
    fn chat_types_reach_their_listeners() {
        let mut channels = Channels::default();
        let heard = channels.hears(&line(2, 3, true));
        assert_eq!(heard, Some(Heard { prefix: Some(0x1c06), out: false }));
        let set = |kind: u32| [0, SELECT_CHAT_TYPE, 0xff, 2, 0, kind.to_le_bytes()[0], 0, 0, 0];
        assert_eq!(channels.apply(Some(2), &set(ALLIES)), Ok(true));
        assert_eq!(channels.kind(2), ALLIES);
        assert_eq!(channels.hears(&line(2, 3, true)), None, "an enemy");
        assert_eq!(channels.hears(&line(2, 4, false)).unwrap().prefix, Some(0x1c03));
        channels.apply(Some(2), &set(ENEMIES)).unwrap();
        assert!(channels.hears(&line(2, 3, true)).is_some());
        assert_eq!(channels.hears(&line(2, 4, false)), None, "an ally");
        channels.apply(Some(2), &set(CUSTOM)).unwrap();
        assert!(channels.hears(&line(2, 4, false)).is_some(), "every flag starts set");
        let unchoose = [0, SELECT_CUSTOM_PLAYER, 0xff, 2, 0, 4, 0, 0, 0, 0];
        assert_eq!(channels.apply(Some(2), &unchoose), Ok(true));
        assert_eq!(channels.hears(&line(2, 4, false)), None, "not chosen");
        let choose = [0, SELECT_CUSTOM_PLAYER, 0xff, 2, 0, 4, 0, 0, 0, 1];
        assert_eq!(channels.apply(Some(2), &choose), Ok(true));
        assert_eq!(channels.hears(&line(2, 4, true)).unwrap().prefix, Some(0x1c05));
        assert_eq!(channels.hears(&line(2, 2, false)).unwrap().prefix, Some(0x1c05), "itself");
        channels.apply(Some(2), &set(9)).unwrap();
        assert_eq!(channels.hears(&line(2, 4, false)), None, "an unknown type reaches nobody");
        assert_eq!(channels.hears(&line(2, 2, false)), Some(Heard { prefix: None, out: false }));
    }

    /// A speaker who is out is heard only by the out, with the out prefix; a speaker not in the
    /// game is not heard; the messages from no player change nothing, and other messages are
    /// not these.
    #[test]
    fn the_out_and_the_absent() {
        let mut channels = Channels::default();
        let mut out = line(2, 3, false);
        out.speaker_out = true;
        assert_eq!(channels.hears(&out), None, "the living do not hear the out");
        out.listener_out = true;
        assert_eq!(channels.hears(&out), Some(Heard { prefix: Some(0x1c06), out: true }));
        let mut absent = line(2, 3, false);
        absent.speaker_in_game = false;
        assert_eq!(channels.hears(&absent), None);
        let set = [0, SELECT_CHAT_TYPE, 0xff, 2, 0, 2, 0, 0, 0];
        assert_eq!(channels.apply(None, &set), Ok(true));
        assert_eq!(channels.kind(2), EVERYONE, "no player, no change");
        assert_eq!(channels.apply(Some(2), &[0, 0x4c, 0, 0, 0]), Ok(false));
        assert_eq!(channels.apply(Some(2), &set[..7]), Err(Error::Truncated));
        channels.set(2, CUSTOM, 1 << 4);
        assert_eq!(channels.kind(2), CUSTOM, "the type and the recipients at once");
        assert!(channels.hears(&line(2, 4, false)).is_some(), "player 4 chosen");
        assert_eq!(channels.hears(&line(2, 3, false)), None, "player 3 not");
        channels.set(17, ALLIES, 0);
        assert_eq!(channels.kind(16), EVERYONE, "a player past the table changes nothing");
    }

    /// Every flag starts at 1, as `EEPlayer::InitializeState` (00557182) sets `+0xb2c[17]`; a
    /// file's flags replace one player's and keep its type.
    #[test]
    fn every_recipient_by_default_and_a_files_flags() {
        let mut channels = Channels::default();
        assert!((0..17).all(|p| channels.custom_of(p) == CUSTOM_ALL), "all set");
        channels.set(3, CUSTOM, CUSTOM_ALL);
        channels.load_custom(3, 1 << 5);
        assert_eq!((channels.kind(3), channels.custom_of(3)), (CUSTOM, 1 << 5));
        assert!(channels.hears(&line(3, 5, false)).is_some(), "the flagged");
        assert_eq!(channels.hears(&line(3, 4, false)), None, "the rest");
        channels.load_custom(17, 0);
        assert_eq!(channels.custom_of(17), 0, "past the table");
    }
}
