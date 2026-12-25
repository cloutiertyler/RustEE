//! What the lobby's citizen bonus and game option check boxes send, as the originals build them:
//! pure rules for the messages, which the lobby then carries out.
//!
//! The lobby (`EEUIELE*`) sends two kinds of message to the host (`0xff`): game option messages
//! (`FUN_005d01f4(option, value, name)`) and player messages (the object at vtable `0x0082898c`:
//! colour `(0xaa, 0xff, 0xff)`, kind at `+0x10`, slot at `+0x18`, value at `+0x1c`).

/// The citizen bonus's player message kind (`+0x10 == 4`; a ready state's is 5).
pub const PLAYER_CITIZEN_BONUS: u8 = 4;

/// A player message: its kind, the slot it concerns and its value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlayerMessage {
    pub kind: u8,
    pub slot: u8,
    pub value: u32,
}

/// `005c992b`, the citizen bonus combo: sends kind 4 with the entry plus one for the slot's
/// block, unless the entry is the block's own current choice (`local_10 - 1 == entry`, where
/// `local_10` is the block's `+0x2c`, 0 until one is chosen): `current` is that count. Nothing
/// for no entry (-1).
pub fn citizen_bonus(slot: u8, entry: i32, current: u32) -> Option<PlayerMessage> {
    assert!(entry >= -1, "an entry or none");
    assert!(current <= 20, "a count of the list, or none");
    if entry == -1 || i64::from(current) - 1 == i64::from(entry) {
        return None;
    }
    let message = PlayerMessage {
        kind: PLAYER_CITIZEN_BONUS,
        slot,
        value: u32::try_from(entry + 1).expect("a chosen entry"),
    };
    assert_eq!(message.value as i32, entry + 1, "the entry plus one");
    Some(message)
}

/// How many other game option check boxes the lobby has besides Record Games.
pub const CHECK_COUNT: usize = 5;

/// The lobby's other game option check boxes, each a handler of the same shape as Record
/// Games: when the box's state differs from the kept byte it sends game option `option` with
/// the state and keeps it. The kept byte is the lobby's copy of the option word's `+0x4xx`
/// byte (`DAT_00918c1d` onward), and the box a control of form 26.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Check {
    /// `EEUIELEGameRevealMap::ProcessEvent` 005cee29: option 0xd, `+0x403` (`DAT_00918c1f`).
    RevealMap,
    /// `EEUIELEGameTeamIslands::ProcessEvent` 005ceed9: option 0xc, `+0x406` (`DAT_00918c22`),
    /// the box the form's records call "Custom Civ?" and `notes/network_transport.md` the
    /// custom civilizations flag.
    TeamIslands,
    /// `EEUIELEGameLockTeams::ProcessEvent` 005cf039: option 0xe, `+0x401` (`DAT_00918c1d`).
    LockTeams,
    /// `EEUIELEGameLockSpeed::ProcessEvent` 005cf199: option 0xf, `+0x402` (`DAT_00918c1e`).
    LockSpeed,
    /// `EEUIELEGameCheatCodes::ProcessEvent` 005cf0e9: option 0x10, `+0x404` (`DAT_00918c20`).
    CheatCodes,
}

impl Check {
    pub const ALL: [Check; CHECK_COUNT] = [
        Check::RevealMap,
        Check::TeamIslands,
        Check::LockTeams,
        Check::LockSpeed,
        Check::CheatCodes,
    ];

    /// Its place in [`crate::setup::Extras::checks`].
    pub fn index(self) -> usize {
        let index = Check::ALL.iter().position(|c| *c == self).expect("listed");
        assert!(index < CHECK_COUNT, "a box of the five");
        index
    }

    /// The game option message it sends (`FUN_005d01f4`'s first argument).
    pub fn option(self) -> u8 {
        let option = match self {
            Check::RevealMap => 0xd,
            Check::TeamIslands => 0xc,
            Check::LockTeams => 0xe,
            Check::LockSpeed => 0xf,
            Check::CheatCodes => 0x10,
        };
        assert!((0xc..=0x10).contains(&option), "after Record Games' 0xb");
        option
    }

    /// The form 26 control of its check box (records "M-SS Game Op Check Box 1" to "5").
    pub fn control(self) -> u32 {
        let control = match self {
            Check::RevealMap => 2716,
            Check::TeamIslands => 2717,
            Check::LockTeams => 2718,
            Check::LockSpeed => 2719,
            Check::CheatCodes => 2720,
        };
        assert!((2716..=2720).contains(&control), "between Record Games and Victory");
        control
    }
}

/// `005cee29`, `005ceed9`, `005cf039`, `005cf199` and `005cf0e9`: the check box `check`'s new
/// state `checked` against the kept one. The option and the value to send, when it changed.
pub fn game_check(check: Check, checked: bool, kept: bool) -> Option<(u8, u8)> {
    let sent = (checked != kept).then_some((check.option(), u8::from(checked)));
    assert!(sent.is_none_or(|(option, _)| option == check.option()), "its own option");
    assert!(sent.is_none() || checked != kept, "only a change is sent");
    sent
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `005c992b`: kind 4 with the entry plus one, nothing for the list's last entry.
    #[test]
    fn the_citizen_bonus_sends_the_entry_plus_one() {
        assert_eq!(
            citizen_bonus(3, 1, 4),
            Some(PlayerMessage { kind: PLAYER_CITIZEN_BONUS, slot: 3, value: 2 })
        );
        assert_eq!(citizen_bonus(3, 3, 4), None, "the block already holds entry 3 plus one");
        assert_eq!(citizen_bonus(3, -1, 4), None);
        assert_eq!(
            citizen_bonus(0, 0, 0),
            Some(PlayerMessage { kind: PLAYER_CITIZEN_BONUS, slot: 0, value: 1 }),
            "a block with none chosen takes the first"
        );
    }

    /// `005cef89`: option 0xb with the state, only on a change.
    #[test]
    fn the_other_check_boxes_send_their_options() {
        let sent = |check, checked, kept| game_check(check, checked, kept);
        assert_eq!(sent(Check::RevealMap, true, false), Some((0xd, 1)));
        assert_eq!(sent(Check::TeamIslands, true, false), Some((0xc, 1)));
        assert_eq!(sent(Check::LockTeams, false, true), Some((0xe, 0)));
        assert_eq!(sent(Check::LockSpeed, true, false), Some((0xf, 1)));
        assert_eq!(sent(Check::CheatCodes, true, false), Some((0x10, 1)));
        assert_eq!(sent(Check::CheatCodes, true, true), None, "no change, nothing sent");
        for (at, check) in Check::ALL.iter().enumerate() {
            assert_eq!(check.index(), at);
        }
    }
}
