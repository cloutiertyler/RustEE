//! The mouse's two options, applied to the window (`notes/platform.md` 6.1): the sensitivity
//! the confined pointer moves by (`platform::Window::set_pointer_speed`, the original storing
//! it at the pointer's `+0x88` as the options load and on the settings screen's OK,
//! `FUN_005c76a2`) and the orientation, `Right Hand Mouse Orientation`, passed to
//! `UIManager::SetMouseLeftHanded(value == 0)` (10078fd1) as the game starts (part-028) and on OK,
//! which swaps the engine's left and right buttons. Both follow the options file whenever the
//! settings screen writes it.

use platform::{Button, Event};

/// The mouse options in force, and the options' writes they were read after.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mouse {
    left_handed: bool,
    sensitivity: f32,
    seen: u64,
}

impl Mouse {
    /// Reads the options under `here` and gives the window their sensitivity.
    pub fn start(window: &mut platform::Window, here: &std::path::Path) -> Mouse {
        let seen = crate::preferences::saves();
        let kept = crate::preferences::Preferences::load(here);
        let mouse =
            Mouse { left_handed: !kept.right_hand_mouse, sensitivity: kept.mouse_speed(), seen };
        window.set_pointer_speed(mouse.sensitivity);
        assert!(mouse.sensitivity >= crate::preferences::SENSITIVITY_MIN, "the form's least");
        assert!(mouse.seen <= crate::preferences::saves(), "writes only grow");
        mouse
    }

    /// Takes a frame's `events`: reads the options again when they were written since, then
    /// swaps the buttons when left-handed.
    pub fn frame(
        &mut self,
        window: &mut platform::Window,
        events: &mut [Event],
        here: &std::path::Path,
    ) {
        if crate::preferences::saves() != self.seen {
            *self = Mouse::start(window, here);
        }
        if self.left_handed {
            swap(events);
        }
        assert_eq!(self.seen, self.seen.min(crate::preferences::saves()), "read after writes");
        assert!(self.sensitivity.is_finite(), "a sensitivity");
    }
}

/// The left and right buttons of every press and release in `events` exchanged, as the
/// engine's left-handed mouse exchanges its two button entities; the middle button stays.
pub fn swap(events: &mut [Event]) {
    let other = |button: Button| match button {
        Button::Left => Button::Right,
        Button::Right => Button::Left,
        Button::Middle => Button::Middle,
    };
    let count = events.len();
    for event in events.iter_mut() {
        match event {
            Event::MouseDown { button, .. } | Event::MouseUp { button, .. } => {
                *button = other(*button);
            }
            _ => {}
        }
    }
    assert_eq!(events.len(), count, "nothing added or dropped");
    assert!(other(other(Button::Left)) == Button::Left, "an exchange");
}

#[cfg(test)]
mod tests {
    use platform::{Button, Event};

    /// Left-handed, a left press is the right button's and a right release the left's; the
    /// middle button, moves and keys are untouched.
    #[test]
    fn left_handed_exchanges_the_buttons() {
        let mut events = [
            Event::MouseDown { button: Button::Left, x: 1, y: 2 },
            Event::MouseUp { button: Button::Right, x: 3, y: 4 },
            Event::MouseDown { button: Button::Middle, x: 5, y: 6 },
            Event::MouseMoved { x: 7, y: 8 },
        ];
        super::swap(&mut events);
        assert_eq!(events[0], Event::MouseDown { button: Button::Right, x: 1, y: 2 });
        assert_eq!(events[1], Event::MouseUp { button: Button::Left, x: 3, y: 4 });
        assert_eq!(events[2], Event::MouseDown { button: Button::Middle, x: 5, y: 6 });
        assert_eq!(events[3], Event::MouseMoved { x: 7, y: 8 });
    }
}
