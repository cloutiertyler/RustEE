//! What the storm does next: a gesture of a few frames, aimed at what the last frame showed.
//! They lean toward the deep states: a unit is selected before the panel is pressed, and a
//! pressed square is mostly followed by a click on something.

#![cfg(test)]

use super::random::Random;
use super::seen::{Seen, Unit};
use super::step::Step;
use platform::{Button, Key};

/// A gesture's name, for the report, and its frames.
pub type Gesture = (&'static str, Vec<Vec<Step>>);

/// The keys pressed: every one the platform knows, and the letter it types if one does.
fn keys() -> Vec<(Key, Option<char>)> {
    let known = (0..=Key::MAX).filter_map(|key| platform::scan_code(key).map(|code| (key, code)));
    known.map(|(key, code)| (key, crate::input_script::letter_of(code))).collect()
}

/// The next gesture over `seen`; `linked` leaves out what is done to the world itself.
pub fn next(random: &mut Random, seen: &Seen, linked: bool) -> Gesture {
    if seen.form.is_some() && random.chance(90) {
        return over_form(random, seen);
    }
    if seen.units.is_empty() {
        return anywhere(random, seen);
    }
    // Walls, gates, buildings and aimed orders at the map's edge.
    if seen.aiming && random.chance(15) {
        return ("aimed at the edge", at_the_edge(random, seen));
    }
    if seen.aiming && random.chance(70) {
        return ("aimed click", aimed(random, seen));
    }
    match random.below(100) {
        0..=9 => ("camera", vec![vec![look(random, seen)]]),
        10..=29 => ("select", select(random, seen)),
        30..=48 if !seen.squares.is_empty() => {
            let at = *random.pick(&seen.squares);
            (
                "square",
                modified(random, |random| {
                    let button = if random.chance(80) { Button::Left } else { Button::Right };
                    click(button, at)
                }),
            )
        }
        30..=60 => ("order", order(random, seen)),
        61..=65 => ("box", drag(random, Button::Left)),
        66..=68 => ("double click", {
            let at = target(random, seen);
            let mut frames = click(Button::Left, at);
            frames.extend(click(Button::Left, at));
            frames
        }),
        69..=78 => ("key", key(random)),
        79..=83 if !seen.panel.is_empty() => {
            let at = *random.pick(&seen.panel);
            let button = if random.chance(80) { Button::Left } else { Button::Right };
            ("panel", modified(random, |_| click(button, at)))
        }
        79..=86 => ("minimap", minimap(random, seen)),
        87..=88 => ("wheel", vec![vec![wheel(random)]]),
        89 => ("grab", drag(random, Button::Middle)),
        90 if random.chance(40) => ("window", resized(random)),
        90 | 91 => ("wait", vec![Vec::new(); random.below(60) as usize + 1]),
        92..=97 if !linked => ("world", vec![world(random, seen)]),
        _ => anywhere(random, seen),
    }
}

/// Toward leaving the game: the options form, its Exit or Resign, and Yes.
pub fn leave(random: &mut Random, seen: &Seen) -> Gesture {
    let frames = match seen.form {
        Some(0) if !seen.controls.is_empty() => click(Button::Left, seen.controls[0]),
        Some(crate::hud::OPTIONS_FORM) if !seen.ways_out.is_empty() => {
            click(Button::Left, *random.pick(&seen.ways_out))
        }
        Some(_) => pressed(platform::KEY_ESCAPE, None),
        // F10, by its DirectInput code (`crate::hotkeys`).
        None => {
            let key = (0..=Key::MAX).find(|key| platform::scan_code(*key) == Some(0x44));
            pressed(key.expect("F10"), None)
        }
    };
    ("leaving", frames)
}

/// The camera at an edge of the map, then a click or a drag over it, with an order or a wall
/// being aimed.
fn at_the_edge(random: &mut Random, seen: &Seen) -> Vec<Vec<Step>> {
    #[allow(clippy::cast_precision_loss, reason = "a map's side")]
    let (middle, share) = (seen.side as f32 / 2.0, random.below(1000) as f32 / 1000.0);
    // The map is the diamond in its grid: the middles of the grid's sides are its corners.
    let along = middle * share;
    let far = middle * 2.0 - 1.0;
    let place = *random.pick(&[
        (along, middle - along),
        (middle + along, along),
        (far - along, middle + along),
        (middle - along, far - along),
    ]);
    let mut frames = vec![vec![Step::Look(place.0, place.1)], Vec::new()];
    frames.extend(match random.below(3) {
        0 => click(Button::Left, point(random)),
        _ => drag(random, Button::Left),
    });
    frames
}

/// Over an open form, or in the menus: mostly its controls.
fn over_form(random: &mut Random, seen: &Seen) -> Gesture {
    let control = |random: &mut Random| {
        if seen.controls.is_empty() || random.chance(8) {
            return point(random);
        }
        // Exit and Resign end the storm's game: seldom, so that it goes deep.
        let (x, y) = *random.pick(&seen.controls);
        let out = |w: &(i32, i32)| (w.0 - x).abs() < 160 && (w.1 - y).abs() < 14;
        if seen.ways_out.iter().any(out) && random.chance(95) {
            return (1, 1);
        }
        (x, y)
    };
    match random.below(100) {
        0..=66 => {
            let at = control(random);
            ("control", click(Button::Left, at))
        }
        67..=70 => {
            let at = control(random);
            let mut frames = click(Button::Left, at);
            frames.extend(click(Button::Left, at));
            ("control twice", frames)
        }
        71..=74 => {
            let (from, to) = (control(random), point(random));
            ("control dragged", dragged(random, Button::Left, from, to))
        }
        75..=77 => (
            "form wheel",
            vec![vec![Step::Moved(control(random).0, control(random).1), wheel(random)]],
        ),
        78..=85 => ("form typing", typing(random)),
        86..=92 => ("form key", key(random)),
        93 => ("escape", pressed(platform::KEY_ESCAPE, None)),
        94 if random.chance(40) => ("form window", resized(random)),
        94 | 95 => ("form wait", vec![Vec::new(); random.below(30) as usize + 1]),
        _ => anywhere(random, seen),
    }
}

/// What no person means to do: presses and releases without each other, anywhere, off the frame
/// too, two buttons at once, and the window losing the keyboard.
fn anywhere(random: &mut Random, seen: &Seen) -> Gesture {
    let button = *random.pick(&[Button::Left, Button::Right, Button::Middle]);
    let (x, y) = if random.chance(15) {
        (random.between(-50, 5000), random.between(-50, 5000))
    } else if random.chance(50) && !seen.units.is_empty() {
        target(random, seen)
    } else {
        point(random)
    };
    let step = match random.below(6) {
        0 => Step::Down(button, x, y),
        1 => Step::Up(button, x, y),
        2 => Step::Focus(random.chance(50)),
        3 => return ("typing", typing(random)),
        4 => return ("anywhere", click(button, (x, y))),
        _ => Step::Moved(x, y),
    };
    ("stray", vec![vec![step]])
}

/// A pixel of the frame, its edges and corners more often than their share.
fn point(random: &mut Random) -> (i32, i32) {
    let (width, height) = crate::display::frame();
    let mut along = |size: u32| {
        let last = i32::try_from(size).expect("a frame's side") - 1;
        match random.below(20) {
            0 => 0,
            1 => last,
            _ => random.between(0, last),
        }
    };
    (along(width), along(height))
}

/// Something in view: a unit (the living and the dead alike, whoever's), or the ground.
fn target(random: &mut Random, seen: &Seen) -> (i32, i32) {
    let on_screen: Vec<(i32, i32)> = seen.units.iter().filter_map(|u| u.pixel).collect();
    if on_screen.is_empty() || random.chance(40) {
        return point(random);
    }
    let (x, y) = *random.pick(&on_screen);
    (x + random.between(-3, 3), y - random.between(0, 8))
}

pub fn click(button: Button, (x, y): (i32, i32)) -> Vec<Vec<Step>> {
    vec![vec![Step::Moved(x, y), Step::Down(button, x, y)], vec![Step::Up(button, x, y)]]
}

fn dragged(
    random: &mut Random,
    button: Button,
    (x, y): (i32, i32),
    (to_x, to_y): (i32, i32),
) -> Vec<Vec<Step>> {
    let middle = Step::Moved((x + to_x) / 2, (y + to_y) / 2);
    let mut frames = vec![
        vec![Step::Moved(x, y), Step::Down(button, x, y)],
        vec![middle],
        vec![Step::Moved(to_x, to_y)],
        vec![Step::Up(button, to_x, to_y)],
    ];
    // Something else in the middle of it, now and then: the window's size, a key, the keyboard.
    if random.chance(20) {
        let between = match random.below(3) {
            0 => resized(random).remove(0),
            1 => key(random).remove(0),
            _ => vec![Step::Focus(false)],
        };
        frames.insert(2, between);
    }
    frames
}

fn drag(random: &mut Random, button: Button) -> Vec<Vec<Step>> {
    let (from, to) = (point(random), point(random));
    dragged(random, button, from, to)
}

fn wheel(random: &mut Random) -> Step {
    if random.chance(70) {
        Step::Wheel(random.between(-8, 8) * 1000, false)
    } else {
        Step::Wheel(random.between(-300_000, 300_000), true)
    }
}

fn pressed(key: Key, types: Option<char>) -> Vec<Vec<Step>> {
    let mut down = vec![Step::KeyDown(key)];
    down.extend(types.map(Step::Text));
    vec![down, vec![Step::KeyUp(key)]]
}

/// A key, alone or with Shift, Control or Alt.
fn key(random: &mut Random) -> Vec<Vec<Step>> {
    let keys = keys();
    let (key, letter) = *random.pick(&keys);
    modified(random, |_| pressed(key, letter))
}

/// `inner` with Shift, Control or Alt held around it, half the time.
fn modified(
    random: &mut Random,
    inner: impl FnOnce(&mut Random) -> Vec<Vec<Step>>,
) -> Vec<Vec<Step>> {
    let mut frames = inner(random);
    if random.chance(60) {
        return frames;
    }
    let held = *random.pick(&[platform::KEY_SHIFT, platform::KEY_CONTROL, platform::KEY_ALT]);
    frames.insert(0, vec![Step::KeyDown(held)]);
    frames.push(vec![Step::KeyUp(held)]);
    frames
}

/// Words typed, some of them the game's own, and Return after most.
fn typing(random: &mut Random) -> Vec<Vec<Step>> {
    let long = "w".repeat(300);
    let words =
        ["hello", "", "999999", "-1", "a/b\\c:d", "\u{e9}t\u{e9} \u{4e16}\u{1f600}", " ", &long];
    let word = *random.pick(&words);
    let mut frames: Vec<Vec<Step>> = vec![word.chars().map(Step::Text).collect()];
    for _ in 0..random.below(4) {
        frames.extend(pressed(platform::KEY_BACKSPACE, None));
    }
    if random.chance(70) {
        frames.extend(pressed(platform::KEY_RETURN, None));
    }
    frames
}

fn resized(random: &mut Random) -> Vec<Vec<Step>> {
    const SIZES: [(u32, u32); 8] = [
        (320, 240),
        (640, 480),
        (800, 600),
        (1024, 768),
        (1280, 400),
        (400, 900),
        (321, 241),
        (999, 701),
    ];
    let (width, height) = *random.pick(&SIZES);
    vec![vec![Step::Size(width, height)]]
}

fn minimap(random: &mut Random, seen: &Seen) -> Vec<Vec<Step>> {
    let Some([left, top, right, bottom]) = seen.minimap else { return drag(random, Button::Left) };
    let mut inside =
        || (random.between(left, right.max(left)), random.between(top, bottom.max(top)));
    let (from, to) = (inside(), inside());
    match random.below(4) {
        0 => click(Button::Left, from),
        1 | 2 => click(Button::Right, from),
        _ => dragged(random, Button::Left, from, to),
    }
}

/// The camera to a unit, the map's edge or corner, or anywhere on it.
fn look(random: &mut Random, seen: &Seen) -> Step {
    #[allow(clippy::cast_precision_loss, reason = "a map's side")]
    let side = seen.side.max(1) as f32;
    let mut along = || match random.below(4) {
        0 => 0.0,
        1 => side - 1.0,
        #[allow(clippy::cast_precision_loss, reason = "a share")]
        _ => side * random.below(1000) as f32 / 1000.0,
    };
    let anywhere = (along(), along());
    let own = random.chance(60);
    let there: Vec<&Unit> =
        seen.units.iter().filter(|u| u.alive && (u.owner == seen.person) == own).collect();
    let (x, y) =
        if there.is_empty() || random.chance(20) { anywhere } else { random.pick(&there).at };
    Step::Look(x, y)
}

/// One of the person's own units in view clicked, or shown first: a class at a time, so that
/// the many citizens are chosen no more often than the one Town Center.
fn select(random: &mut Random, seen: &Seen) -> Vec<Vec<Step>> {
    let own: Vec<&Unit> = seen.units.iter().filter(|u| u.alive && u.owner == seen.person).collect();
    if own.is_empty() {
        return click(Button::Left, point(random));
    }
    let mut classes: Vec<u16> = own.iter().map(|u| u.class).collect();
    classes.sort_unstable();
    classes.dedup();
    let class = *random.pick(&classes);
    let of_class: Vec<&&Unit> = own.iter().filter(|u| u.class == class).collect();
    let unit = **random.pick(&of_class);
    match unit.pixel {
        Some((x, y)) => {
            modified(random, |random| click(Button::Left, (x, y - random.between(0, 6))))
        }
        // Its click comes once the camera has moved there: mid-frame, a little above the
        // panels.
        None => {
            let (width, height) = crate::display::frame();
            let half = |side: u32| i32::try_from(side / 2).expect("a frame's side");
            let mut frames = vec![vec![Step::Look(unit.at.0, unit.at.1)]];
            frames.extend(click(Button::Left, (half(width), half(height) - 2)));
            frames
        }
    }
}

/// A right click, the way the person orders what is selected.
fn order(random: &mut Random, seen: &Seen) -> Vec<Vec<Step>> {
    let at = target(random, seen);
    if random.chance(15) {
        let to = point(random);
        return dragged(random, Button::Right, at, to);
    }
    modified(random, |_| click(Button::Right, at))
}

/// Something to do with a mode: mostly a click, or the drag of a wall.
fn aimed(random: &mut Random, seen: &Seen) -> Vec<Vec<Step>> {
    let at = target(random, seen);
    match random.below(10) {
        0..=5 => modified(random, |_| click(Button::Left, at)),
        6 | 7 => {
            let to = target(random, seen);
            dragged(random, Button::Left, at, to)
        }
        8 => click(Button::Right, at),
        _ => pressed(platform::KEY_ESCAPE, None),
    }
}

/// Something befalls the world: a unit made near where the person looks, one of the chosen
/// killed or attacked, a new epoch.
fn world(random: &mut Random, seen: &Seen) -> Vec<Step> {
    let alive: Vec<&Unit> = seen.units.iter().filter(|u| u.alive).collect();
    if random.chance(4) {
        return vec![Step::Army(random.below(1 << 30))];
    }
    match random.below(10) {
        0..=4 => {
            let owner = match random.below(10) {
                0..=6 => seen.person,
                _ => u8::try_from(random.below(u32::from(seen.players))).expect("a player"),
            };
            let class = u16::try_from(random.below(u32::from(seen.classes.max(1)))).unwrap();
            #[allow(clippy::cast_precision_loss, reason = "a few tiles")]
            let mut near = |at: f32| at + random.between(-6, 6) as f32;
            let at = (near(seen.looking.0), near(seen.looking.1));
            vec![Step::Made(owner, class, at.0, at.1)]
        }
        5 | 6 if !seen.selected.is_empty() => vec![Step::Killed(*random.pick(&seen.selected))],
        7 | 8 if !seen.selected.is_empty() => {
            let target = *random.pick(&seen.selected);
            let others = alive.iter().filter(|u| u.owner != seen.person && u.owner != 0);
            others.take(8).map(|u| Step::Sent(u.id, target)).collect()
        }
        9 if random.chance(20) => {
            let epoch = u8::try_from(random.below(u32::from(crate::setup::EPOCHS))).unwrap();
            vec![Step::Epoch(seen.person, epoch)]
        }
        _ => vec![Step::Killed(random.pick(&seen.units).id)],
    }
}
