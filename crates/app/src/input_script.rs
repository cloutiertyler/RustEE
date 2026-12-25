//! A headless run's input (`--input FILE`, with `--capture`): what the mouse and keyboard do at
//! which frame, and the frames to write on the way, so any screen the game can reach is drawn
//! without a window and compared with the original's pictures (`notes/interface.md` 19).
//!
//! One step a line, its frame first; `#` starts a comment:
//!
//! - `20 move X Y`: the mouse goes there.
//! - `20 click X Y`, `20 right X Y`: a press there, and the release a frame later.
//! - `20 drag X Y X2 Y2`: a left press, the way over the next frame, the release after it.
//! - `20 key NAME`, `20 down NAME`, `20 up NAME`: a key pressed and let go, or held.
//! - `20 text WORDS`: characters typed.
//! - `20 capture FILE`: that frame's picture, a BMP.

use platform::{Button, Event, Key};

/// The most steps a script gives.
const STEPS_MAX: usize = 4096;

#[derive(Clone, Debug, PartialEq, Eq)]
enum Step {
    Event(Event),
    Capture(String),
}

/// A script's steps, in the order of their frames.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Script {
    steps: Vec<(u64, Step)>,
}

/// The DirectInput codes of the letters a to z and of F1 to F12.
const LETTERS: [u8; 26] = [
    0x1e, 0x30, 0x2e, 0x20, 0x12, 0x21, 0x22, 0x23, 0x17, 0x24, 0x25, 0x26, 0x32, 0x31, 0x18, 0x19,
    0x10, 0x13, 0x1f, 0x14, 0x16, 0x2f, 0x11, 0x2d, 0x15, 0x2c,
];
const FUNCTIONS: [u8; 12] =
    [0x3b, 0x3c, 0x3d, 0x3e, 0x3f, 0x40, 0x41, 0x42, 0x43, 0x44, 0x57, 0x58];

/// The letter the key of DirectInput code `code` types, if it is a letter's.
#[cfg(test)]
pub fn letter_of(code: u8) -> Option<char> {
    let at = LETTERS.iter().position(|c| *c == code)?;
    char::from_digit(u32::try_from(at).expect("one of 26") + 10, 36)
}

/// The DirectInput code of a letter (`h`), a function key (`f10`) or the comma (`comma`).
fn code_named(name: &str) -> Option<u8> {
    let function = name.strip_prefix('f').and_then(|n| n.parse::<usize>().ok());
    if let Some(number) = function {
        return number.checked_sub(1).and_then(|at| FUNCTIONS.get(at)).copied();
    }
    // The comma: the idle soldier's key (`crate::hotkeys`).
    if name == "comma" {
        return Some(0x33);
    }
    let &[letter] = name.as_bytes() else { return None };
    let code = letter.checked_sub(b'a').and_then(|at| LETTERS.get(usize::from(at))).copied();
    assert!(code != Some(0), "scan code 0 is no key");
    assert!(code.is_none() || letter.is_ascii_lowercase(), "a letter's");
    code
}

/// The key a script names: a letter or digit, or one of the named ones.
fn key_named(name: &str) -> Option<Key> {
    let named = [
        ("escape", platform::KEY_ESCAPE),
        ("return", platform::KEY_RETURN),
        ("tab", platform::KEY_TAB),
        ("space", platform::KEY_SPACE),
        ("shift", platform::KEY_SHIFT),
        ("control", platform::KEY_CONTROL),
        ("alt", platform::KEY_ALT),
        ("delete", platform::KEY_DELETE),
        ("left", platform::KEY_LEFT),
        ("right", platform::KEY_RIGHT),
        ("up", platform::KEY_UP),
        ("down", platform::KEY_DOWN),
        ("0", platform::KEY_ZERO),
    ];
    assert!(named.iter().all(|(n, _)| n.is_ascii()), "plain names");
    let digit = || name.parse::<usize>().ok().filter(|d| (1..=9).contains(d));
    let scanned = || {
        let code = code_named(name)?;
        (0..=Key::MAX).find(|key| platform::scan_code(*key) == Some(code))
    };
    let found = named.iter().find(|(n, _)| *n == name).map(|(_, key)| *key);
    let found = found.or_else(|| digit().map(|d| platform::KEY_DIGITS[d - 1])).or_else(scanned);
    assert!(found.is_none() || !name.is_empty(), "a key has a name");
    found
}

impl Script {
    /// The script in `text`, or the line that does not read.
    pub fn parse(text: &str) -> Result<Script, String> {
        let mut steps = Vec::new();
        for line in text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
            let bad = || format!("--input: not a step: {line}");
            let (frame, rest) = line.split_once(' ').ok_or_else(bad)?;
            let frame: u64 = frame.parse().map_err(|_| bad())?;
            let (action, rest) = rest.split_once(' ').ok_or_else(bad)?;
            let read = steps_of(frame, action, rest.trim()).ok_or_else(bad)?;
            steps.extend(read);
            if steps.len() > STEPS_MAX {
                return Err(format!("--input: more than {STEPS_MAX} steps"));
            }
        }
        // Stable: a frame's steps stay in the file's order.
        steps.sort_by_key(|(frame, _)| *frame);
        assert!(steps.len() <= STEPS_MAX, "bounded");
        assert!(steps.windows(2).all(|pair| pair[0].0 <= pair[1].0), "in order");
        Ok(Script { steps })
    }

    /// The events of `frame`.
    pub fn events(&self, frame: u64) -> Vec<Event> {
        let of_frame = self.steps.iter().filter(|(at, _)| *at == frame);
        let events: Vec<Event> = of_frame
            .filter_map(|(_, step)| match step {
                Step::Event(event) => Some(*event),
                Step::Capture(_) => None,
            })
            .collect();
        assert!(events.len() <= self.steps.len(), "some of the steps");
        assert!(!events.contains(&Event::Closed), "a script closes no window");
        events
    }

    /// The files `frame` is written to.
    pub fn captures(&self, frame: u64) -> impl Iterator<Item = &str> {
        assert!(self.steps.len() <= STEPS_MAX, "bounded");
        assert!(frame < u64::MAX, "a frame");
        self.steps.iter().filter(move |(at, _)| *at == frame).filter_map(|(_, step)| match step {
            Step::Capture(file) => Some(file.as_str()),
            Step::Event(_) => None,
        })
    }

    /// The frames the script takes: one past its last step's, 0 without steps.
    pub fn frames(&self) -> u64 {
        let frames = self.steps.last().map_or(0, |(frame, _)| frame.saturating_add(1));
        assert!(self.steps.is_empty() || frames > 0, "a step takes a frame");
        assert!(self.steps.iter().all(|(at, _)| *at < frames), "every step within");
        frames
    }
}

/// The steps of one line: `action` at `frame` with its arguments in `rest`.
fn steps_of(frame: u64, action: &str, rest: &str) -> Option<Vec<(u64, Step)>> {
    assert!(!action.contains(' '), "one word");
    let numbers: Option<Vec<i32>> = rest.split_whitespace().map(|w| w.parse().ok()).collect();
    let event = |later: u64, event| (frame.saturating_add(later), Step::Event(event));
    let press = |button, x, y| {
        let (down, up) = (Event::MouseDown { button, x, y }, Event::MouseUp { button, x, y });
        vec![event(0, Event::MouseMoved { x, y }), event(0, down), event(1, up)]
    };
    let steps = match (action, numbers.as_deref()) {
        ("move", Some(&[x, y])) => vec![event(0, Event::MouseMoved { x, y })],
        ("click", Some(&[x, y])) => press(Button::Left, x, y),
        ("right", Some(&[x, y])) => press(Button::Right, x, y),
        ("drag", Some(&[x, y, across, down])) => {
            let (x2, y2, button) = (across, down, Button::Left);
            vec![
                event(0, Event::MouseMoved { x, y }),
                event(0, Event::MouseDown { button, x, y }),
                event(1, Event::MouseMoved { x: x2, y: y2 }),
                event(3, Event::MouseUp { button, x: x2, y: y2 }),
            ]
        }
        ("key", _) => {
            let key = key_named(rest)?;
            vec![event(0, Event::KeyDown(key)), event(1, Event::KeyUp(key))]
        }
        ("down", _) => vec![event(0, Event::KeyDown(key_named(rest)?))],
        ("up", _) => vec![event(0, Event::KeyUp(key_named(rest)?))],
        ("text", _) => rest.chars().map(|c| event(0, Event::Text(c))).collect(),
        ("capture", _) if !rest.is_empty() => vec![(frame, Step::Capture(rest.to_owned()))],
        _ => return None,
    };
    assert!(steps.iter().all(|(at, _)| *at >= frame), "never before its line's frame");
    Some(steps)
}

#[cfg(test)]
mod tests {
    use super::Script;
    use platform::{Button, Event};

    /// A script's lines become events at their frames, releases a frame after their presses,
    /// and its captures name their files; a line that does not read is an error.
    #[test]
    fn a_script_gives_each_frame_its_events() {
        let text = "# a comment\n9 capture b c.bmp\n2 click 10 20\n2 key escape\n5 text hi\n";
        let script = Script::parse(text).unwrap();
        assert_eq!(script.frames(), 10, "to its last step");
        let (x, y, button) = (10, 20, Button::Left);
        let pressed = script.events(2);
        assert_eq!(pressed[..2], [Event::MouseMoved { x, y }, Event::MouseDown { button, x, y }]);
        assert_eq!(pressed[2], Event::KeyDown(platform::KEY_ESCAPE));
        let released = script.events(3);
        assert_eq!(released[0], Event::MouseUp { button, x, y });
        assert_eq!(script.events(5), [Event::Text('h'), Event::Text('i')]);
        assert_eq!(script.captures(9).collect::<Vec<_>>(), ["b c.bmp"]);
        assert!(script.captures(2).next().is_none());
        for bad in ["click 1 2", "3 click 1", "3 key nosuch", "3 wave 1 2", "x move 1 2"] {
            assert!(Script::parse(bad).is_err(), "{bad}");
        }
        // A letter and a function key go by their DirectInput codes.
        assert!(Script::parse("1 key h\n1 key f10").is_ok());
    }
}
