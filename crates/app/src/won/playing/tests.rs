//! The LAN game's small decisions, without a world or a socket: why a removal happened, and
//! what the person is told of the chat messages in a tick (`EEMInGameChat::Execute` 004b78c7,
//! `EEMSelectPlayerChatType` and `EEMSelectCustomPlayer`, as `lockstep::original_chat` reads
//! them). A tick's inputs come from the network, so a short, wrong or noisy message must give
//! no note or a bounded one, never a panic.

use super::*;

/// A real message of `kind` from `slot` with `values`, as the original's encoder writes it.
fn message(kind: u8, slot: u8, values: &[u32]) -> Vec<u8> {
    let fields = Fields::new(kind, slot, values).unwrap();
    let mut out = [0u8; 32];
    let length = messages::encode(&fields, &mut out).unwrap();
    out[..length as usize].to_vec()
}

/// An accented letter goes and comes back as the one byte code page 1252 gives it, as NeoEE keeps
/// it, and a character the page lacks as a question mark; a long line is cut.
#[test]
fn a_chat_line_is_a_byte_a_character() {
    assert_eq!(chat_bytes("d\u{e9}j\u{e0} \u{2019}\0"), b"d\xe9j\xe0 \x92");
    assert_eq!(chat_text(b"d\xe9j\xe0 \x92"), "d\u{e9}j\u{e0} \u{2019}");
    assert_eq!(chat_bytes("\u{4e2d}"), b"?");
    assert_eq!(chat_bytes(&"\u{e9}".repeat(500)).len(), CHAT_CHARACTERS_MAX);
}

fn told(audiences: &mut [(u8, u32); AUDIENCES], player: u8, message: &[u8]) -> Vec<Note> {
    let mut notes = Vec::new();
    told_message(audiences, (player, message), &mut notes);
    notes
}

/// Out of sync outranks everything; then lagging, left and lost, in that order of the flags.
#[test]
fn a_removals_reason_goes_by_the_strongest_flag() {
    for booted in [false, true] {
        for exiting in [false, true] {
            assert_eq!(reason(true, booted, exiting), Removal::OutOfSync);
        }
    }
    assert_eq!(reason(false, true, true), Removal::Lagging, "booted beats exiting");
    assert_eq!(reason(false, true, false), Removal::Lagging);
    assert_eq!(reason(false, false, true), Removal::Left);
    assert_eq!(reason(false, false, false), Removal::Lost);
}

/// Everyone lost while the others loaded has a line at the start, nobody else.
#[test]
fn the_absent_are_told_of_at_the_start() {
    let mut notes = Vec::new();
    tell_absent(0, &mut notes);
    assert!(notes.is_empty(), "nobody lost");
    tell_absent(0b1000_0000_0000_0100, &mut notes);
    let lost = |player| Note::Removed { player, reason: Removal::Lost };
    assert_eq!(notes, vec![lost(2), lost(15)]);
}

/// A chat line the original's encoder wrote is heard as the player's, in the bytes it carried;
/// a line cut inside its header says nothing.
#[test]
fn a_chat_line_is_heard_as_written() {
    let fields = Fields::new(IN_GAME_CHAT, 3, &[]).unwrap();
    let mut out = [0u8; 512];
    let length = messages::encode_text(&fields, &[], b"well played", &mut out).unwrap();
    let chat = &out[..length as usize];
    let mut audiences = [(0, 0); AUDIENCES];
    let notes = told(&mut audiences, 3, chat);
    assert_eq!(
        notes,
        [Note::Said { player: 3, text: "well played".to_owned(), prefix: None, out: false }]
    );
    for cut in 0..5 {
        assert!(told(&mut audiences, 3, &chat[..cut]).is_empty(), "cut at {cut}");
    }
    assert_eq!(audiences, [(0, 0); AUDIENCES], "chat changes no audience");
}

/// A chat type is clamped to the three the original has, and kept per player; a custom
/// recipient sets or clears one bit; a recipient past 31 changes nothing but is still
/// reported; a player past the sixteenth shares the last row.
#[test]
fn audiences_are_kept_per_player_and_bounded() {
    let mut audiences = [(0, 0); AUDIENCES];
    let notes = told(&mut audiences, 2, &message(SELECT_CHAT_TYPE, 2, &[2]));
    assert_eq!(notes, [Note::Audience { player: 2, kind: 2, custom: 0 }]);
    let notes = told(&mut audiences, 2, &message(SELECT_CHAT_TYPE, 2, &[99]));
    assert_eq!(notes, [Note::Audience { player: 2, kind: 3, custom: 0 }], "clamped to 3");
    told(&mut audiences, 2, &message(SELECT_CUSTOM_PLAYER, 2, &[5, 1]));
    told(&mut audiences, 2, &message(SELECT_CUSTOM_PLAYER, 2, &[7, 1]));
    let notes = told(&mut audiences, 2, &message(SELECT_CUSTOM_PLAYER, 2, &[5, 0]));
    assert_eq!(notes, [Note::Audience { player: 2, kind: 3, custom: 1 << 7 }]);
    let notes = told(&mut audiences, 2, &message(SELECT_CUSTOM_PLAYER, 2, &[40, 1]));
    assert_eq!(notes, [Note::Audience { player: 2, kind: 3, custom: 1 << 7 }], "past 31: ignored");
    assert_eq!(audiences[1], (0, 0), "another player's row is its own");
    told(&mut audiences, 200, &message(SELECT_CHAT_TYPE, 0, &[1]));
    assert_eq!(audiences[AUDIENCES - 1].0, 1, "a player past the rows takes the last");
}

/// Messages of the audience kinds cut short read their missing fields as zero or off rather
/// than as an error; other kinds, and no message at all, tell nothing.
#[test]
fn short_and_unknown_messages_tell_little() {
    let mut audiences = [(1, 0b100); AUDIENCES];
    let notes = told(&mut audiences, 1, &[0, SELECT_CHAT_TYPE]);
    assert_eq!(notes, [Note::Audience { player: 1, kind: 0, custom: 0b100 }], "no word: type 0");
    let notes = told(&mut audiences, 1, &[0, SELECT_CUSTOM_PLAYER, 0, 0, 0, 2, 0, 0, 0]);
    assert_eq!(notes.len(), 1, "a recipient with no flag byte is off");
    assert!(told(&mut audiences, 1, &[]).is_empty());
    assert!(told(&mut audiences, 1, &[0]).is_empty());
    assert!(told(&mut audiences, 1, &[0, 0x48, 1, 2, 3, 4, 5, 6]).is_empty(), "not chat");
}

/// Seeded noise of any kind and length never panics and never leaves a chat type past 3.
#[test]
fn noise_keeps_the_audiences_in_range() {
    let mut state = 0x9e37_79b9_7f4a_7c15u64;
    let mut next = move || {
        state ^= state >> 12;
        state ^= state << 25;
        state ^= state >> 27;
        state.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 33
    };
    let mut audiences = [(0, 0); AUDIENCES];
    for _ in 0..5000 {
        let length = usize::try_from(next() % 40).unwrap();
        let mut bytes: Vec<u8> = (0..length).map(|_| u8::try_from(next() % 256).unwrap()).collect();
        if bytes.len() > 1 && next() % 2 == 0 {
            bytes[1] = [IN_GAME_CHAT, SELECT_CHAT_TYPE, SELECT_CUSTOM_PLAYER]
                [usize::try_from(next() % 3).unwrap()];
        }
        let player = u8::try_from(next() % 256).unwrap();
        told(&mut audiences, player, &bytes);
        assert!(audiences.iter().all(|a| a.0 <= 3), "{audiences:?}");
    }
}

/// The diplomacy form's OK sends an 0xa2 only for a box that differs from the flag, as
/// 005c5995 compares each row with `+0xb2c + index`: with every flag 1 at first
/// (`EEPlayer::InitializeState` 00557182), ticked boxes send nothing and an unticked one
/// sends; the world's row, the person's own row and the rows past the world's players never.
#[test]
fn only_changed_boxes_are_sent() {
    let all = lockstep::original_chat::CUSTOM_ALL;
    assert_eq!(boxes_changed(all, all, (2, 4)), 0, "ticked as the flags are");
    assert_eq!(boxes_changed(all, all & !(1 << 3), (2, 4)), 1 << 3, "player 3 unticked");
    assert_eq!(boxes_changed(all, all & !0b101, (2, 4)), 0, "the world's and own rows");
    assert_eq!(boxes_changed(all, 0b1111, (2, 4)), 0, "rows past the players");
    assert_eq!(boxes_changed(0, 0b1010, (5, 17)), 0b1010, "a file's flags of 0");
}

/// A refused civilization is told to everyone: the host's chat type goes back to everyone,
/// and its line comes as the host's chat. Without the language file there is no line.
#[test]
fn a_refused_civilization_is_said_to_everyone() {
    let said = refusal_messages("Player 'Al' has a civilization");
    assert_eq!(said.len(), 2);
    let mut audiences = [(2u8, 0u32); AUDIENCES];
    told(&mut audiences, 1, &said[0]);
    assert_eq!(audiences[1].0, 0, "to everyone");
    let notes = told(&mut audiences, 1, &said[1]);
    assert!(
        matches!(&notes[..], [Note::Said { player: 1, text, .. }] if text.ends_with("civilization")),
        "{notes:?}"
    );
    assert!(refusal_messages("").is_empty(), "nothing to say");
}

/// The dump's file name is the original's format of the date and time: the epoch's first
/// second, a leap day, and 2026-12-14 01:45:09 UTC.
#[test]
fn a_dump_is_named_by_its_time() {
    assert_eq!(dump_name(0), "OOS 1970.01.01 - 00h.00m.00s.log");
    assert_eq!(dump_name(951_782_400 + 3_723), "OOS 2000.02.29 - 01h.02m.03s.log");
    assert_eq!(dump_name(1_797_212_709), "OOS 2026.12.14 - 01h.45m.09s.log");
}

/// A save request's `+0x1d` says whether the server's form closes once its copy is written
/// (`SaveGameFromMessage_004b890f`): the save screen's request (005d6215) clears it, an
/// automatic save's (00545c14) sets it; both are saved by every peer, the automatic one
/// trimmed after.
#[test]
fn the_save_screens_request_closes_the_form() {
    for (narrow, autosave) in [(0u8, false), (1, true)] {
        let request = lockstep::original_save::Request {
            from_slot: FROM_HOST,
            load: false,
            quiet: narrow,
            clock: 81_000,
            wait_id: 3,
            autosave,
            word_10: 0,
            name: b"Town.ees",
        };
        let mut bytes = [0u8; 64];
        let length = lockstep::original_save::write(&request, &mut bytes).unwrap() as usize;
        let mut audiences = [(0u8, 0u32); AUDIENCES];
        let notes = told(&mut audiences, 1, &bytes[..length]);
        let closes_form = narrow == 0;
        let name = "Town.ees".to_owned();
        let clock = 81_000;
        let save = Note::Save { player: 1, name, autosave, closes_form, clock };
        assert_eq!(notes, [save], "{narrow}");
    }
}

/// A host lost while the game loads is told of in the lobby's words when the game came from the
/// lobby, and as string 0x271b when it was joined by its address (`CancelGame` 0065fb7c); a 0x23
/// says 0x2717 for a removal, 0x271b for a host that left and nothing for a booted player,
/// whichever way the game was joined (00401743).
#[test]
fn a_host_lost_while_loading_is_told_by_the_lobby() {
    let gone = crate::host_lines::HOST_GONE;
    let words = "The captain has dissolved the game.";
    assert_eq!(lost_while_loading(Some(words)), Note::Dissolved(words.to_owned()));
    assert_eq!(lost_while_loading(None), Note::Dismissed { string: gone });
    let told = [5, 6, 7, 0].map(dismissal);
    assert_eq!(told, [Some(crate::host_lines::REMOVED), Some(0), Some(gone), None]);
}

/// A save changes the game that goes on (`game::saving`), so a joiner makes each of the host's
/// saves once: the request sent or delivered again makes none, also after a later save, while
/// a new host's first save, whose wait id starts again at 1, is made.
#[test]
fn a_save_request_heard_again_is_not_made_again() {
    let mut last = None;
    let heard = [
        ((40, 1), true),
        ((40, 1), false),
        ((90, 2), true),
        ((40, 1), false),
        ((90, 2), false),
        ((300, 1), true),
        ((90, 2), false),
    ];
    for (asked, new) in heard {
        assert_eq!(new_save(last, asked), new, "{asked:?} after {last:?}");
        if new {
            last = Some(asked);
        }
    }
    assert_eq!(last, Some((300, 1)));
}
