//! The keys reported down and not yet up, so that none stays down for the game when the window
//! loses the keyboard: a key let go in another program is never reported up, and a Shift or a
//! Control held through Command-Tab would stay held in every place that follows them. The
//! original cannot have this: DirectInput gives its keyboard back with a fresh state.

use crate::{Event, Key};

/// The most keys followed at once: more than anyone holds.
const HELD_MAX: usize = 64;

/// The keys down now, in the order they went down.
#[derive(Debug, Default)]
pub(crate) struct HeldKeys {
    down: Vec<Key>,
}

impl HeldKeys {
    /// Follows the keys of events just reported.
    pub(crate) fn follow(&mut self, events: &[Event]) {
        let before = self.down.len();
        for event in events {
            match *event {
                Event::KeyDown(key) if !self.down.contains(&key) && self.down.len() < HELD_MAX => {
                    self.down.push(key);
                }
                Event::KeyUp(key) => self.down.retain(|held| *held != key),
                _ => {}
            }
        }
        assert!(self.down.len() <= HELD_MAX, "bounded");
        assert!(self.down.len() <= before + events.len(), "a key an event at most");
    }

    /// The keyboard is lost: every key held goes up.
    pub(crate) fn let_go(&mut self, events: &mut Vec<Event>) {
        let before = events.len();
        events.extend(self.down.drain(..).map(Event::KeyUp));
        assert!(self.down.is_empty(), "nothing held");
        assert!(events.len() - before <= HELD_MAX, "once each");
    }

    /// The keyboard is back: the modifiers held at that moment (`held`, by key) go down.
    pub(crate) fn take_up(&mut self, held: &[(Key, bool)], events: &mut Vec<Event>) {
        assert!(held.len() <= HELD_MAX, "a few modifiers");
        let before = events.len();
        for (key, down) in held {
            if *down && !self.down.contains(key) {
                events.push(Event::KeyDown(*key));
            }
        }
        let added = events[before..].to_vec();
        self.follow(&added);
        assert!(added.len() <= held.len(), "a key down each at most");
    }
}

#[cfg(test)]
mod tests {
    use super::HeldKeys;
    use crate::{Event, KEY_ALT, KEY_CONTROL, KEY_LEFT, KEY_SHIFT};

    /// Shift and an arrow held as the window loses the keyboard both go up, once; a key already
    /// up does not. Coming back with Control held, Control goes down, and up with its own event.
    #[test]
    fn keys_held_go_up_with_the_focus_and_modifiers_come_back() {
        let mut held = HeldKeys::default();
        held.follow(&[
            Event::KeyDown(KEY_SHIFT),
            Event::KeyDown(KEY_LEFT),
            Event::KeyDown(KEY_SHIFT),
            Event::KeyDown(KEY_ALT),
            Event::KeyUp(KEY_ALT),
        ]);
        let mut events = Vec::new();
        held.let_go(&mut events);
        assert_eq!(events, [Event::KeyUp(KEY_SHIFT), Event::KeyUp(KEY_LEFT)]);
        events.clear();
        held.let_go(&mut events);
        assert!(events.is_empty(), "once");
        held.take_up(&[(KEY_SHIFT, false), (KEY_CONTROL, true)], &mut events);
        assert_eq!(events, [Event::KeyDown(KEY_CONTROL)]);
        events.clear();
        held.follow(&[Event::KeyUp(KEY_CONTROL)]);
        held.let_go(&mut events);
        assert!(events.is_empty(), "let go already");
    }
}
