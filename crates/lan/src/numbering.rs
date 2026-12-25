//! The original host's slot numbers, for tests. The original's server gives its first client
//! network slot 0 and counts up from there; the port's gives the slots from 1, which a client
//! cannot tell from a game somebody left. So a joiner of the port's host never sits in slot 0,
//! as the first joiner of an original host does, unless its datagrams are renumbered on the
//! way: from the host one lower ([`from_host`]), to it one higher ([`to_host`]). No game uses it.

use lockstep::original_engine as engine;
use lockstep::original_game as game;
use lockstep::original_lobby as lobby;
use lockstep::original_migration::MIGRATION_SLOT_INFO;
use lockstep::original_server::CLIENT_SLOTS;

/// Where a tick's and a tick's answer's inputs begin.
const TICK_INPUTS: usize = 13;
const ANSWER_INPUTS: usize = 15;

/// An opened datagram of the port's host as an original host would number it.
pub fn from_host(datagram: &mut [u8]) {
    let length = datagram.len();
    renumber(datagram, |slot| if (1..=CLIENT_SLOTS).contains(&slot) { slot - 1 } else { slot });
    assert_eq!(datagram.len(), length, "in place");
    assert!(datagram.len() < 4 || datagram[2] != CLIENT_SLOTS, "one lower");
}

/// A datagram for the port's host from a client an original host numbered.
pub fn to_host(datagram: &mut [u8]) {
    let length = datagram.len();
    renumber(datagram, |slot| if slot < CLIENT_SLOTS { slot + 1 } else { slot });
    assert_eq!(datagram.len(), length, "in place");
    assert!(datagram.len() < 4 || datagram[3] != 0, "one higher");
}

/// Every slot byte of `datagram`, its inputs' among them, through `change`.
fn renumber(datagram: &mut [u8], change: impl Fn(u8) -> u8) {
    if datagram.len() < 4 {
        return;
    }
    message(datagram, &change);
    let mut at = match datagram[1] {
        engine::TICK => TICK_INPUTS,
        engine::TICK_RESPONSE => ANSWER_INPUTS,
        _ => return,
    };
    for _ in 0..=u8::MAX {
        let Ok((input, _)) = game::next(datagram.get(at..).unwrap_or_default()) else { break };
        let end = at + input.len();
        message(&mut datagram[at..end], &change);
        at = end;
    }
    assert_eq!(at, datagram.len(), "every input renumbered");
}

/// The slot bytes of one message: the two of its header, and those its type carries. A removal
/// (0x2b) names a world player, not a slot (`RemovePlayerFromGameInProgress` lle:1005499e).
fn message(bytes: &mut [u8], change: &impl Fn(u8) -> u8) {
    assert!(bytes.len() >= 4, "a header");
    let carried = match bytes[1] {
        engine::CONNECTION_RESPONSE => Some(9),
        engine::RECONNECTION_RESPONSE => Some(8),
        lobby::START_LOADING_RESPONSE | lobby::LOAD_MAIN_SCREEN_RESPONSE => Some(5),
        lobby::PLAYER_SLOT | MIGRATION_SLOT_INFO => Some(6),
        _ => None,
    };
    for at in [Some(2), Some(3), carried].into_iter().flatten() {
        if let Some(slot) = bytes.get_mut(at) {
            *slot = change(*slot);
        }
    }
    assert!(carried.is_none_or(|at| at >= 4), "past the header");
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A tick with a removal, a slot info and an order: each slot in it goes one lower and comes
    /// back; the host's own, everyone's and the player removed stay.
    #[test]
    fn a_ticks_slots_go_down_and_come_back() {
        let mut tick = vec![0, engine::TICK, 0xff, 0xfe, 9, 0, 0, 0, 7, 20, 1, 0, 3];
        tick.extend([0, engine::REMOVE_PLAYER, 0xff, 0xfe, 2, 0, 1, 0]);
        tick.extend([0, MIGRATION_SLOT_INFO, 0xff, 0xfe, 0, 3, 1]);
        tick.extend([0, 0x48, 0xff, 1, 0, 5, 0, 0, 1]);
        let before = tick.clone();
        from_host(&mut tick);
        assert_eq!(tick[..13], before[..13], "the host's, to everyone");
        assert_eq!((tick[17], tick[27], tick[31]), (2, 0, 0));
        to_host(&mut tick);
        assert_eq!(tick, before);
    }

    /// The answer that seats a client in slot 1 seats it in slot 0.
    #[test]
    fn the_first_client_sits_in_slot_0() {
        let mut answer = vec![0, engine::CONNECTION_RESPONSE, 0xff, 0xfe, 1, 0, 0, 0, 1, 1];
        from_host(&mut answer);
        assert_eq!(answer[8..], [1, 0], "its block stays");
        let mut request = [0, engine::CONNECTION_REQUEST, 0xff, 0xff];
        to_host(&mut request);
        assert_eq!(request[2..], [0xff, 0xff], "nobody's yet");
    }
}
