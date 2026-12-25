//! A trace's steps and their text: a line a frame, its steps apart by `;`. Most are the window's
//! events; a few are done to the game around them, so that what the storm looks for happens
//! often enough: the camera put somewhere, a unit made, killed, or sent at another.

#![cfg(test)]

use game::command::{Action, Command};
use platform::{Button, Event, Key};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Step {
    Moved(i32, i32),
    Down(Button, i32, i32),
    Up(Button, i32, i32),
    Wheel(i32, bool),
    KeyDown(Key),
    KeyUp(Key),
    Text(char),
    Focus(bool),
    /// The window is closed.
    Closed,
    /// The window's new size.
    Size(u32, u32),
    /// The camera looks at this map point.
    Look(f32, f32),
    /// A unit of the class is made for the player there.
    Made(u8, u16, f32, f32),
    /// The unit's owner destroys it.
    Killed(u32),
    /// The unit's owner orders it at another: a fight, or a priest's conversion.
    Sent(u32, u32),
    /// The player comes to the epoch.
    Epoch(u8, u8),
    /// Every player has an army, from the seed.
    Army(u32),
    /// The same, all of them in one place.
    Clash(u32),
}

fn letter(button: Button) -> char {
    match button {
        Button::Left => 'l',
        Button::Right => 'r',
        Button::Middle => 'm',
    }
}

impl Step {
    /// The window's event, for a step that is one.
    pub fn event(&self) -> Option<Event> {
        Some(match *self {
            Step::Moved(x, y) => Event::MouseMoved { x, y },
            Step::Down(button, x, y) => Event::MouseDown { button, x, y },
            Step::Up(button, x, y) => Event::MouseUp { button, x, y },
            Step::Wheel(delta_y_thousandths, precise) => {
                Event::Wheel { delta_y_thousandths, precise }
            }
            Step::KeyDown(key) => Event::KeyDown(key),
            Step::KeyUp(key) => Event::KeyUp(key),
            Step::Text(character) => Event::Text(character),
            Step::Focus(gained) => Event::Focus(gained),
            Step::Closed => Event::Closed,
            _ => return None,
        })
    }

    /// Whether the step is done to the game, not to the window.
    pub fn on_world(&self) -> bool {
        self.event().is_none() && !matches!(self, Step::Size(..))
    }

    pub fn befall(self, world: &mut game::world::World<'_>, camera: &mut view::scene::Camera) {
        let owner = |unit: u32| world.unit(unit).map_or(0, |u| u.owner);
        let owners = match self {
            Step::Killed(unit) | Step::Sent(unit, _) => owner(unit),
            _ => 0,
        };
        let mut order = |player: u8, action: Action| {
            let command = Command { tick: world.tick(), player, sequence: u32::MAX, action };
            let _ = world.submit(command);
        };
        match self {
            Step::Look(x, y) => camera.target = (x, y, camera.target.2),
            Step::Killed(unit) => order(owners, Action::Delete { unit }),
            Step::Sent(unit, target) => order(owners, Action::Attack { unit, target }),
            // What is refused (off the map, no room) is not there: no matter.
            Step::Made(player, class, x, y) => {
                let _ = world.spawn(player, class, x, y, None);
            }
            Step::Epoch(player, epoch) => world.set_epoch(player, epoch),
            Step::Army(seed) => army(world, seed, false),
            Step::Clash(seed) => army(world, seed, true),
            _ => {}
        }
    }
}

/// Gives every player who has units some more round them, 40 of a few classes: the same in every
/// world alike. They stand round their own first unit, or `together` round the first player's.
fn army(world: &mut game::world::World<'_>, seed: u32, together: bool) {
    let home = |world: &game::world::World<'_>, player: u8| {
        let mut units = world.units().iter().filter(|u| u.alive && u.owner == player);
        units.next().map(|u| (u.x, u.y))
    };
    let place = home(world, 1).filter(|_| together);
    let mut random = super::Random::new(u64::from(seed));
    let classes = (0..u16::MAX).find(|c| world.class(*c).is_none()).unwrap_or(u16::MAX);
    for player in 1..world.player_count() {
        let Some((x, y)) = place.or_else(|| home(world, player)) else { continue };
        for _ in 0..8 {
            let class = u16::try_from(random.below(u32::from(classes))).expect("a class");
            for _ in 0..5 {
                #[allow(clippy::cast_precision_loss, reason = "a few tiles")]
                let mut near = |at: f32| at + random.between(-12, 12) as f32;
                let _ = world.spawn(player, class, near(x), near(y), None);
            }
        }
    }
}

/// The steps of a frame as a line of a trace.
pub fn line(steps: &[Step]) -> String {
    let words: Vec<String> = steps
        .iter()
        .map(|step| match *step {
            Step::Moved(x, y) => format!("m {x} {y}"),
            Step::Down(button, x, y) => format!("d {} {x} {y}", letter(button)),
            Step::Up(button, x, y) => format!("u {} {x} {y}", letter(button)),
            Step::Wheel(delta, precise) => format!("w {delta} {}", u8::from(precise)),
            Step::KeyDown(key) => format!("k {key}"),
            Step::KeyUp(key) => format!("K {key}"),
            Step::Text(character) => format!("t {}", u32::from(character)),
            Step::Focus(gained) => format!("f {}", u8::from(gained)),
            Step::Size(width, height) => format!("size {width} {height}"),
            Step::Look(x, y) => format!("look {x} {y}"),
            Step::Made(player, class, x, y) => format!("made {player} {class} {x} {y}"),
            Step::Killed(unit) => format!("killed {unit}"),
            Step::Sent(unit, target) => format!("sent {unit} {target}"),
            Step::Epoch(player, epoch) => format!("epoch {player} {epoch}"),
            Step::Army(seed) => format!("army {seed}"),
            Step::Clash(seed) => format!("clash {seed}"),
            Step::Closed => "closed".to_owned(),
        })
        .collect();
    words.join(";")
}

/// The steps of a trace's line.
pub fn parse(line: &str) -> Option<Vec<Step>> {
    line.split(';').filter(|word| !word.is_empty()).map(parse_step).collect()
}

fn parse_step(text: &str) -> Option<Step> {
    fn next<T: std::str::FromStr>(words: &mut std::str::Split<'_, char>) -> Option<T> {
        words.next()?.parse().ok()
    }
    let words = &mut text.split(' ');
    let button = |words: &mut std::str::Split<'_, char>| match words.next()? {
        "l" => Some(Button::Left),
        "r" => Some(Button::Right),
        "m" => Some(Button::Middle),
        _ => None,
    };
    Some(match words.next()? {
        "m" => Step::Moved(next(words)?, next(words)?),
        "d" => Step::Down(button(words)?, next(words)?, next(words)?),
        "u" => Step::Up(button(words)?, next(words)?, next(words)?),
        "w" => Step::Wheel(next(words)?, next::<u8>(words)? != 0),
        "k" => Step::KeyDown(next(words)?),
        "K" => Step::KeyUp(next(words)?),
        "t" => Step::Text(char::from_u32(next(words)?)?),
        "f" => Step::Focus(next::<u8>(words)? != 0),
        "size" => Step::Size(next(words)?, next(words)?),
        "look" => Step::Look(next(words)?, next(words)?),
        "made" => Step::Made(next(words)?, next(words)?, next(words)?, next(words)?),
        "killed" => Step::Killed(next(words)?),
        "sent" => Step::Sent(next(words)?, next(words)?),
        "epoch" => Step::Epoch(next(words)?, next(words)?),
        "army" => Step::Army(next(words)?),
        "clash" => Step::Clash(next(words)?),
        "closed" => Step::Closed,
        _ => return None,
    })
}

/// A frame's line reads back as the steps it was written from.
#[test]
fn a_line_reads_back() {
    let steps = [
        Step::Moved(-3, 700),
        Step::Down(Button::Right, 1, 2),
        Step::Up(Button::Middle, 1, 2),
        Step::Wheel(-3000, true),
        Step::KeyDown(platform::KEY_RETURN),
        Step::KeyUp(platform::KEY_RETURN),
        Step::Text(';'),
        Step::Text(' '),
        Step::Focus(false),
        Step::Size(320, 240),
        Step::Look(1.5, 0.25),
        Step::Made(2, 77, 1.5, 9.0),
        Step::Killed(1 << 24 | 5),
        Step::Sent(7, 8),
        Step::Epoch(1, 13),
        Step::Clash(3),
        Step::Closed,
    ];
    assert_eq!(parse(&line(&steps)).unwrap(), steps);
    assert_eq!(parse("").unwrap(), []);
    assert!(parse("m 1").is_none() && parse("what").is_none());
}
