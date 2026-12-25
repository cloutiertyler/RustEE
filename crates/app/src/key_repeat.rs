//! Key repeat as the original has it (`notes/platform.md` 6). Its keyboard is DirectInput's
//! buffered device, which reports only a key's changes (`ISKeyboard::Refresh` 1004becc), so a
//! game key held acts once; typed characters come through `WM_CHAR`, which the system repeats.
//! The engine's edit box repeats its editing keys by its own clock (`UIEditBox::UpdateKeyboard`
//! 1006e0d2, polls made in `UIEditBox::UIEditBox` 1006a262): while any of Backspace, Delete,
//! the arrows, Home or End is held it acts at once, again after 500 ms, then every 50 ms, one
//! act an update however many intervals have passed (`TMPoll::Poll` counts them and moves its
//! start on by as many).
//!
//! The platform reports the system's repeats as `Event::KeyRepeat`; [`Repeat::retime`] drops
//! those and adds the edit box's own, which only the text boxes take.

/// The edit box's delay before the first repeat (its poll at `+0x11c`) and the interval after
/// (`+0x118`), in milliseconds.
pub const DELAY_MILLISECONDS: u64 = 500;
pub const INTERVAL_MILLISECONDS: u64 = 50;

/// The keys the edit box repeats (`UIEditBox::ProcessInput` 1006d5f8 and
/// `ProcessShiftInput` 1006d7d2).
pub const EDIT_KEYS: [platform::Key; 8] = [
    platform::KEY_BACKSPACE,
    platform::KEY_DELETE,
    platform::KEY_LEFT,
    platform::KEY_RIGHT,
    platform::KEY_HOME,
    platform::KEY_END,
    platform::KEY_UP,
    platform::KEY_DOWN,
];

const _: () = assert!(INTERVAL_MILLISECONDS < DELAY_MILLISECONDS, "the delay is the longer");

/// Where the edit box's repeat stands.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Repeat {
    /// No editing key held.
    #[default]
    Idle,
    /// Held since the first act, waiting out the delay from `since`.
    Delay { since: u64 },
    /// Repeating every interval, the last counted from `since`.
    Repeating { since: u64 },
}

impl Repeat {
    /// One update at `now_milliseconds` with the editing keys `held`: whether the edit box acts
    /// now. The first update a key is held acts (the key's own `KeyDown`).
    pub fn update(&mut self, held: bool, now_milliseconds: u64) -> bool {
        if !held {
            *self = Repeat::Idle;
            return false;
        }
        let (next, act) = match *self {
            Repeat::Idle => (Repeat::Delay { since: now_milliseconds }, true),
            Repeat::Delay { since }
                if now_milliseconds.saturating_sub(since) >= DELAY_MILLISECONDS =>
            {
                (Repeat::Repeating { since: now_milliseconds }, true)
            }
            Repeat::Delay { since } => (Repeat::Delay { since }, false),
            Repeat::Repeating { since } => {
                let passed = now_milliseconds.saturating_sub(since) / INTERVAL_MILLISECONDS;
                (Repeat::Repeating { since: since + passed * INTERVAL_MILLISECONDS }, passed > 0)
            }
        };
        *self = next;
        assert!(*self != Repeat::Idle, "held keys leave idle");
        assert!(!act || held, "acts only while held");
        act
    }

    /// A frame's `events` with the system's repeats dropped and, when the edit box's clock says
    /// so, a `KeyRepeat` added for each editing key in `held` (in the order held). The first
    /// act is the key's own `KeyDown`, already among the events.
    pub fn retime(
        &mut self,
        events: &mut Vec<platform::Event>,
        held: &[platform::Key],
        now_milliseconds: u64,
    ) {
        events.retain(|e| !matches!(e, platform::Event::KeyRepeat(_)));
        let editing: Vec<platform::Key> =
            held.iter().copied().filter(|k| EDIT_KEYS.contains(k)).collect();
        let first = *self == Repeat::Idle;
        let act = self.update(!editing.is_empty(), now_milliseconds);
        if act && !first {
            events.extend(editing.iter().map(|k| platform::Event::KeyRepeat(*k)));
        }
        assert!(editing.len() <= EDIT_KEYS.len(), "each key once");
        assert!(editing.is_empty() == (*self == Repeat::Idle), "idle without editing keys");
    }
}

#[cfg(test)]
mod tests {
    use super::Repeat;
    use platform::{Event, KEY_BACKSPACE};

    /// A key held acts at once, not again until 500 ms, then every 50 ms, once an update even
    /// after a long update; letting go starts over.
    #[test]
    fn the_edit_box_repeats_after_half_a_second() {
        let mut repeat = Repeat::default();
        assert!(repeat.update(true, 1000), "at once");
        assert!(!repeat.update(true, 1499), "the delay");
        assert!(repeat.update(true, 1500), "the first repeat");
        assert!(!repeat.update(true, 1549));
        assert!(repeat.update(true, 1550), "every 50 ms");
        assert!(repeat.update(true, 1720), "once for three intervals");
        assert!(!repeat.update(true, 1749), "counted on from 1700");
        assert!(repeat.update(true, 1750));
        assert!(!repeat.update(false, 1760), "let go");
        assert!(repeat.update(true, 1770), "a new press acts at once");
    }

    /// The system's repeats are dropped, the edit box's added for the editing keys held, and
    /// the press still acts first.
    #[test]
    fn repeats_are_retimed() {
        let mut repeat = Repeat::default();
        let mut events = vec![Event::KeyDown(KEY_BACKSPACE)];
        repeat.retime(&mut events, &[KEY_BACKSPACE], 0);
        assert_eq!(events, [Event::KeyDown(KEY_BACKSPACE)], "the press is the first act");
        let mut events = vec![Event::KeyRepeat(KEY_BACKSPACE)];
        repeat.retime(&mut events, &[KEY_BACKSPACE], 100);
        assert!(events.is_empty(), "the system's repeat dropped");
        let mut events = Vec::new();
        repeat.retime(&mut events, &[KEY_BACKSPACE, 0x7777], 500);
        assert_eq!(events, [Event::KeyRepeat(KEY_BACKSPACE)], "only editing keys repeat");
    }
}
