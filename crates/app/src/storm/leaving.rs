//! One person of a LAN storm who leaves on purpose while the others play on, by Exit and a while
//! over the statistics or by closing the window; and a host who saves everyone's game first.
//!
//! - `EE_STORM_PEOPLE=N` sets how many play.
//! - `EE_STORM_LEAVES=PERSON:FRAME[:closed]`: who leaves (person 0 hosts), from which of their
//!   frames, with `closed` by the window's close.
//! - `EE_STORM_SAVES=FRAME`: the host saves from that frame on, and who leaves waits for it.
//! - `EE_STORM_CLASH=1`: everyone's army starts in one place, so that a fight is on.

#![cfg(test)]

use super::gestures::{self, Gesture};
use super::random::Random;
use super::seen::Seen;
use super::step::Step;
use platform::Button;
use std::sync::atomic::{AtomicBool, Ordering};

/// How many of the leaver's frames pass over the statistics, and how long each lasts at least:
/// the others' go on at a drawn frame's pace.
const READING_FRAMES: u32 = 1000;
const READING_FRAME_MS: u64 = 50;

/// The host has saved, or nobody was asked to.
static SAVED: AtomicBool = AtomicBool::new(false);

/// What person `at` was asked to do on purpose, as the module's words have it.
pub fn asked(at: usize) -> Option<Purpose> {
    let number = |text: &str| text.parse::<u64>().expect("a number");
    let saves = super::asked("SAVES").map(|frame| number(&frame));
    if saves.is_none() {
        SAVED.store(true, Ordering::Relaxed);
    }
    let leaves = super::asked("LEAVES").and_then(|text| {
        let mut words = text.split(':');
        let who = number(words.next().expect("PERSON"));
        let from = number(words.next().expect("FRAME"));
        (who == at as u64).then(|| (from, words.next() == Some("closed")))
    });
    let saves = saves.filter(|_| at == 0);
    (saves.is_some() || leaves.is_some()).then(|| Purpose { saves, leaves, ..Purpose::default() })
}

/// Whether anyone was asked to leave: the others then stay for the whole storm.
pub fn anyone() -> bool {
    super::asked("LEAVES").is_some()
}

/// What a person does on purpose, as far as it has come.
#[derive(Debug, Default)]
pub struct Purpose {
    /// The frame the host begins to save at.
    saves: Option<u64>,
    /// The frame the person begins to leave at, and whether by closing the window.
    leaves: Option<(u64, bool)>,
    /// The save's name typed, and its button pressed.
    typed: bool,
    pressed: bool,
    read: u32,
    told: Option<i32>,
}

/// What the storm does next for a purpose.
pub enum Next {
    /// Nothing yet: it goes on at random.
    Random,
    Do(Gesture),
    /// The storm is over for the person.
    Over,
}

impl Purpose {
    /// What comes next at the person's frame `frame` over `seen`.
    pub fn next(&mut self, frame: u64, random: &mut Random, seen: &Seen) -> Next {
        if self.saves.is_some_and(|from| frame >= from) {
            return self.save(random, seen);
        }
        match self.leaves {
            Some((from, closed)) if frame >= from && SAVED.load(Ordering::Relaxed) => {
                self.leave(closed, random, seen)
            }
            _ => Next::Random,
        }
    }

    /// The options form's Save Game, a name typed, and the save form's Save.
    fn save(&mut self, random: &mut Random, seen: &Seen) -> Next {
        let click = |at: (i32, i32)| Next::Do(("saving", gestures::click(Button::Left, at)));
        match (seen.form, seen.way_on) {
            _ if self.pressed && seen.form != Some(crate::saves::SAVE_FORM) => {
                println!("storm leaving: tick {}, the host has saved, {:?}", seen.tick, seen.alive);
                self.saves = None;
                SAVED.store(true, Ordering::Relaxed);
                Next::Random
            }
            // A person takes a while over the name, and the game is paused by then.
            (Some(crate::saves::SAVE_FORM), Some(_)) if !self.typed && !random.chance(3) => {
                Next::Do(("saving", vec![Vec::new()]))
            }
            (Some(crate::saves::SAVE_FORM), Some(_)) if !self.typed => {
                self.typed = true;
                Next::Do(("saving", vec!["storm".chars().map(Step::Text).collect()]))
            }
            (Some(crate::saves::SAVE_FORM), Some(at)) if !self.pressed => {
                self.pressed = true;
                click(at)
            }
            // Everyone's copies are being written.
            (Some(crate::saves::SAVE_FORM), _) => Next::Do(("saving", vec![Vec::new()])),
            (Some(crate::hud::OPTIONS_FORM), Some(at)) => click(at),
            _ => Next::Do(gestures::leave(random, seen)),
        }
    }

    fn leave(&mut self, closed: bool, random: &mut Random, seen: &Seen) -> Next {
        if closed {
            println!("storm leaving: tick {}, the window closes, {:?}", seen.tick, seen.alive);
            return Next::Do(("closing", vec![vec![Step::Closed]]));
        }
        if seen.form != self.told {
            let size = crate::display::frame();
            println!(
                "storm leaving: tick {}, form {:?} of {size:?}, ways out {:?}, linked {}, {:?}",
                seen.tick, seen.form, seen.ways_out, seen.linked, seen.alive
            );
            self.told = seen.form;
        }
        if seen.form == Some(crate::summary::SUMMARY_FORM) {
            std::thread::sleep(std::time::Duration::from_millis(READING_FRAME_MS));
            self.read += 1;
            if self.read > READING_FRAMES {
                println!("storm leaving: the statistics are read");
                return Next::Over;
            }
            // A tab or a graph now and then, never the way out.
            let out = |c: &&(i32, i32)| seen.ways_out.iter().all(|w| (w.1 - c.1).abs() > 20);
            let within: Vec<_> = seen.controls.iter().filter(out).copied().collect();
            if within.is_empty() || !random.chance(5) {
                return Next::Do(("reading", vec![Vec::new()]));
            }
            return Next::Do(("reading", gestures::click(Button::Left, *random.pick(&within))));
        }
        if seen.form == Some(crate::hud::OPTIONS_FORM) && !seen.ways_out.is_empty() {
            return Next::Do(("leaving", gestures::click(Button::Left, seen.ways_out[0])));
        }
        Next::Do(gestures::leave(random, seen))
    }
}
