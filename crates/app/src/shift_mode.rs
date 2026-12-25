//! The shift mode's key (`notes/camera_input.md` 5): the main game form binds Shift alone
//! (`EEUIFMainGame::EEUIFMainGame` 0064c8b0 through `UIForm::AddHotKey`), its press to
//! `EEUIEMGEnterShiftMode` (vtable 008348d4, whose handler at 00649adf sends
//! `EEMEnterShiftMode`, 0x88) and its release to `EEUIEMGExitShiftMode` (008348e8, 00649b18,
//! `EEMExitShiftMode`, 0x89), each carrying the game's integer clock (`EEPhysics+0xd0`).
//! Neither asks whether a replay plays. A release the form missed is caught by the physics:
//! every four seconds of game time (`+0xa0` adding the step `+0x98` until 4000), while the person's
//! player is in the mode and Shift is up, it sends the exit again
//! (`EEPhysics::CheckExitShiftMode_00547a03`).
//!
//! The mode itself is the simulation's (`game::command::Action::ShiftMode`), as every peer
//! runs it.

use game::command::Action;
use platform::{Event, KEY_SHIFT};

/// Game milliseconds between the physics' checks (`_DAT_0082cb54`).
const CHECK_MILLISECONDS: f32 = 4000.0;

/// The physics' check's accumulator (`EEPhysics+0xa0`) and the tick it last counted to.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Check {
    elapsed: f32,
    tick: u32,
}

/// What a frame reads of the game: its tick, its integer clock (`EEPhysics+0xd0`), a tick's
/// game milliseconds (`+0x98`), and whether the person's player is in the mode (`+0xb49`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Game {
    pub tick: u32,
    pub clock: u32,
    pub step_milliseconds: f32,
    pub in_mode: bool,
}

impl Game {
    /// `world` as `player` sees it.
    pub fn of(world: &game::world::World<'_>, player: u8) -> Game {
        #[allow(clippy::cast_precision_loss, reason = "a step of under a minute")]
        let step_milliseconds = world.step_milliseconds() as f32;
        let in_mode = world.player(player).is_some_and(|p| p.shift_mode);
        assert!(step_milliseconds > 0.0, "a step of game time");
        assert!(step_milliseconds < 60_000.0, "under a minute");
        Game { tick: world.tick(), clock: world.now_milliseconds(), step_milliseconds, in_mode }
    }
}

/// The most ticks one frame counts for the check; a longer gap (a load) counts this many.
const CHECKS_PER_FRAME_MAX: u32 = 64;

/// The shift mode's messages for one frame: `events` are the frame's, `held` whether Shift is
/// down after them. Returns the actions to send, in order.
pub fn frame(events: &[Event], held: bool, game: Game, check: &mut Check) -> Vec<Action> {
    let clock = game.clock;
    let mut sent: Vec<Action> = events
        .iter()
        .filter_map(|event| match *event {
            Event::KeyDown(KEY_SHIFT) => Some(Action::ShiftMode { on: true, clock }),
            Event::KeyUp(KEY_SHIFT) => Some(Action::ShiftMode { on: false, clock }),
            _ => None,
        })
        .collect();
    // The physics' check, once for each tick that ran since the last frame (none when the
    // world went back, as a load does).
    let ticks = game.tick.saturating_sub(check.tick);
    check.tick = game.tick;
    let mut due = false;
    for _ in 0..ticks.min(CHECKS_PER_FRAME_MAX) {
        check.elapsed += game.step_milliseconds;
        if check.elapsed >= CHECK_MILLISECONDS {
            check.elapsed -= CHECK_MILLISECONDS;
            due |= game.in_mode && !held;
        }
    }
    if due && sent.is_empty() {
        sent.push(Action::ShiftMode { on: false, clock });
    }
    assert!(sent.len() <= events.len() + 1, "a message per Shift event, and one check");
    assert!(check.tick == game.tick, "counted to the world's tick");
    sent
}

#[cfg(test)]
mod tests {
    use super::{Check, Game, frame};
    use game::command::Action;
    use platform::{Event, KEY_SHIFT};

    const GAME: Game = Game { tick: 0, clock: 1234, step_milliseconds: 50.0, in_mode: false };

    /// The press sends the enter and the release the exit, each with the clock; a frame with
    /// no Shift sends nothing while the mode is off.
    #[test]
    fn shift_sends_the_enter_and_the_exit() {
        let mut check = Check::default();
        let down = frame(&[Event::KeyDown(KEY_SHIFT)], true, GAME, &mut check);
        assert_eq!(down, [Action::ShiftMode { on: true, clock: 1234 }]);
        let up = frame(&[Event::KeyUp(KEY_SHIFT)], false, GAME, &mut check);
        assert_eq!(up, [Action::ShiftMode { on: false, clock: 1234 }]);
        let later = Game { tick: 40, ..GAME };
        assert!(frame(&[], false, later, &mut check).is_empty(), "nothing while out of it");
    }

    /// In the mode with Shift up (a release the form missed), the physics' check sends the exit
    /// every four seconds of game time (`DAT_0082cb54`, 4000): at 50 ms a tick, on the eightieth
    /// tick, not the seventy-ninth; with Shift held it sends nothing.
    #[test]
    fn the_check_sends_the_exit_every_four_seconds() {
        let mut check = Check::default();
        let at = |tick| Game { tick, in_mode: true, ..GAME };
        assert!(frame(&[], false, at(60), &mut check).is_empty(), "3000 ms");
        assert!(frame(&[], false, at(79), &mut check).is_empty(), "3950 ms");
        let exit = frame(&[], false, at(80), &mut check);
        assert_eq!(exit, [Action::ShiftMode { on: false, clock: 1234 }], "4000 ms");
        assert!(frame(&[], true, at(120), &mut check).is_empty(), "Shift held");
        assert!(frame(&[], true, at(160), &mut check).is_empty(), "Shift held");
        assert_eq!(frame(&[], false, at(220), &mut check).len(), 0, "the due check passed");
        assert_eq!(frame(&[], false, at(240), &mut check).len(), 1, "the next check");
    }

    /// A world that went back (a load) counts no ticks and sends nothing; a long gap counts at
    /// most 64 ticks (at 100 ms a tick 40 reach the check, which fires, but a frame sends at
    /// most one exit); a step of 0 never reaches it; a Shift event wins over
    /// the check; several events keep their order.
    #[test]
    fn odd_ticks_and_events() {
        let mut check = Check::default();
        let mode = |tick, step| Game { tick, in_mode: true, step_milliseconds: step, ..GAME };
        assert_eq!(
            frame(&[], false, mode(1000, 100.0), &mut check).len(),
            1,
            "a gap sends one exit"
        );
        assert_eq!(check.tick, 1000);
        assert!(frame(&[], false, mode(5, 50.0), &mut check).is_empty(), "back after a load");
        assert_eq!(check.tick, 5, "counted from the loaded world's tick");
        let mut still = Check::default();
        assert!(frame(&[], false, mode(1_000_000, 0.0), &mut still).is_empty(), "no step");
        let mut mixed = Check::default();
        let events =
            [Event::KeyDown(KEY_SHIFT), Event::KeyUp(KEY_SHIFT), Event::KeyDown(KEY_SHIFT)];
        let sent = frame(&events, true, mode(100, 50.0), &mut mixed);
        let ons: Vec<bool> =
            sent.iter().map(|a| matches!(a, Action::ShiftMode { on: true, .. })).collect();
        assert_eq!(ons, [true, false, true], "the events alone, in order");
        let other = [Event::KeyDown(KEY_SHIFT + 1), Event::KeyUp(KEY_SHIFT + 1)];
        assert!(frame(&other, false, GAME, &mut Check::default()).is_empty());
    }
}
