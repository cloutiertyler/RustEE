//! A long game with no window (`--endurance`, which `cargo endurance` runs): every seat played
//! by a computer player, the person's too, one tick and one whole frame at a time through the
//! game's own path (interface, automatic saves, sounds mixed into nothing). It prints a line
//! for every five minutes of game time (frames and ticks: mean, 99th of a hundred, worst) and
//! one for every frame slower than [`STALL_NANOSECONDS`], with where its time went, so a game
//! that slows, grows or stalls shows when and why. Nothing here is read by the simulation.

use crate::timing::{self, STAGE_COUNT, Stage, Timings};
use game::world::World;
use std::io::Write as _;

/// A frame plays a whole tick (50 ms), so a game's hour is 72,000 frames, not 216,000.
pub const FRAME_NANOSECONDS: u64 = 50_000_000;
/// The frames a line sums up: five minutes of game time.
const PERIOD_FRAMES: u64 = 6000;
/// A frame slower than this has a line of its own.
const STALL_NANOSECONDS: u64 = 50_000_000;
/// The most such lines: a game that stalls all the time needs no more to say so.
const STALLS_MAX: u32 = 2000;
/// Frames without a tick after which the game is over: a victory or defeat stops the world.
const STILL_FRAMES_MAX: u32 = 200;
/// Frames the camera rests on one of the person's units before it looks at another.
const LOOK_FRAMES: u64 = 200;

const _: () = assert!(STALL_NANOSECONDS > 0 && PERIOD_FRAMES > LOOK_FRAMES, "lines worth reading");

/// The run's own folder for its automatic saves, removed when it ends.
pub fn saves_folder() -> std::path::PathBuf {
    let folder = std::env::temp_dir().join(format!("ee-endurance-{}", std::process::id()));
    assert!(folder.file_name().is_some(), "a folder of its own");
    assert!(folder.parent().is_some(), "below the system's temporary folder");
    folder
}

/// Moves the camera's point to another of `player`'s units every [`LOOK_FRAMES`], so the frames
/// show bases, armies and workers in turn; and prints the world's size once a period.
pub fn look(world: Option<&World<'_>>, player: u8, frame: u64, target: &mut (f32, f32, f32)) {
    let Some(world) = world else { return };
    assert!(u32::from(player) < world.player_count().into(), "a seat of the game");
    if frame % LOOK_FRAMES == 0 {
        let own = || world.units().iter().filter(|u| u.alive && u.owner == player);
        let count = own().count() as u64;
        // A stride prime to most counts, so that neighbours in the list are not shown in a row.
        let chosen = (count > 0).then(|| (frame / LOOK_FRAMES).wrapping_mul(37) % count);
        if let Some(unit) =
            chosen.and_then(|at| own().nth(usize::try_from(at).expect("below the count")))
        {
            (target.0, target.1) = (unit.x, unit.y);
        }
    }
    if frame % PERIOD_FRAMES == 0 {
        let seats = 0..world.player_count();
        let each: Vec<String> = seats
            .map(|p| world.units().iter().filter(|u| u.alive && u.owner == p).count().to_string())
            .collect();
        say(&format!("world tick {} units {}", world.tick(), each.join(" ")));
    }
    assert!(target.0.is_finite() && target.1.is_finite(), "a point on the map");
}

/// A line out at once: `cargo endurance` reads the process's memory as each arrives.
fn say(line: &str) {
    assert!(!line.is_empty() && !line.contains('\n'), "one line");
    let mut out = std::io::stdout().lock();
    // A closed pipe only means nobody reads on.
    let _ = writeln!(out, "{line}").and_then(|()| out.flush());
}

/// Nanoseconds as milliseconds, for a line.
#[allow(clippy::cast_precision_loss, reason = "a report")]
fn ms(nanoseconds: u64) -> f64 {
    nanoseconds as f64 / 1.0e6
}

/// The mean, the 99th of a hundred and the worst of `times`, in milliseconds; sorts them.
fn spread(times: &mut [u64]) -> (f64, f64, f64) {
    if times.is_empty() {
        return (0.0, 0.0, 0.0);
    }
    times.sort_unstable();
    let count = times.len() as u64;
    let mean = times.iter().sum::<u64>() / count;
    let high = times[(times.len() * 99 / 100).min(times.len() - 1)];
    let worst = times[times.len() - 1];
    assert!(mean <= worst && high <= worst, "the worst is the worst");
    assert!(times[0] <= mean, "a mean is between the ends");
    (ms(mean), ms(high), ms(worst))
}

/// One frame's time by stage, with the ticks' sections when they are timed: what differs
/// between `before` and `after`, the parts under half a millisecond left out.
fn parts(before: &[u64; STAGE_COUNT], after: &[u64; STAGE_COUNT]) -> String {
    let mut text = String::new();
    for ((name, was), is) in timing::NAMES.iter().zip(before).zip(after) {
        assert!(is >= was, "time only adds up");
        if is - was >= 500_000 {
            text += &format!(" {name} {:.1};", ms(is - was));
        }
    }
    text
}

/// The mean milliseconds of each stage over the `frames` between `before` and `after`.
fn averages(before: &[u64; STAGE_COUNT], after: &[u64; STAGE_COUNT], frames: u64) -> String {
    assert!(frames > 0, "a period of frames");
    let spent = before.iter().zip(after).map(|(was, is)| is - was);
    let each = timing::NAMES.iter().zip(spent).map(|(n, t)| format!("{n} {:.2}", ms(t / frames)));
    let text = each.collect::<Vec<_>>().join("; ");
    assert!(text.contains("simulation"), "every stage named");
    text
}

/// Draws `count` frames with `draw` (a tick each), timing every one. Returns the closing line.
pub fn run(count: u64, sections: bool, draw: &mut dyn FnMut(u64, &mut Timings) -> bool) -> String {
    assert!(count > 0, "frames to draw");
    let mut timings = Timings::new(true).with_sections(sections);
    let (mut frames, mut ticks) = (Vec::new(), Vec::new());
    let (mut period, mut period_sections) = ([0; STAGE_COUNT], timing::sections_spent());
    let (mut stalls, mut still, mut drawn) = (0u32, 0u32, 0u64);
    for frame in 0..count {
        let (before, sections_before) = (*timings.totals(), timing::sections_spent());
        let (began, ticked) = (std::time::Instant::now(), timings.ticks());
        timings.begin_frame();
        if !draw(frame, &mut timings) {
            break;
        }
        timings.end_frame();
        let whole = u64::try_from(began.elapsed().as_nanos()).unwrap_or(u64::MAX);
        let after = *timings.totals();
        drawn += 1;
        frames.push(whole);
        let simulated = after[Stage::Simulation as usize] - before[Stage::Simulation as usize];
        if timings.ticks() > ticked {
            ticks.push(simulated);
            still = 0;
        } else {
            still += 1;
        }
        if whole >= STALL_NANOSECONDS && stalls < STALLS_MAX {
            stalls += 1;
            let mut line = format!("stall tick {} {:.1} ms:", timings.ticks(), ms(whole));
            line += &parts(&before, &after);
            for (name, spent) in timing::sections_since(&sections_before) {
                if spent >= 500_000 {
                    line += &format!(" [{name} {:.1}]", ms(spent));
                }
            }
            say(&line);
        }
        if drawn % PERIOD_FRAMES == 0 || still >= STILL_FRAMES_MAX || frame + 1 == count {
            let (frame_count, tick_count) = (frames.len() as u64, (ticks.len() as u64).max(1));
            let (frame_times, tick_times) = (spread(&mut frames), spread(&mut ticks));
            say(&format!(
                "period tick {} frame {:.2} {:.2} {:.2} tick {:.2} {:.2} {:.2}",
                timings.ticks(),
                frame_times.0,
                frame_times.1,
                frame_times.2,
                tick_times.0,
                tick_times.1,
                tick_times.2
            ));
            frames.clear();
            ticks.clear();
            say(&format!("stages {}", averages(&period, &after, frame_count)));
            if sections {
                let names = timing::sections_since(&period_sections);
                let each = names.iter().map(|(n, t)| format!("{n} {:.2}", ms(t / tick_count)));
                say(&format!("sections {}", each.collect::<Vec<_>>().join("; ")));
            }
            (period, period_sections) = (after, timing::sections_spent());
        }
        if still >= STILL_FRAMES_MAX {
            break; // Won or lost: the world stands still.
        }
    }
    assert!(drawn <= count, "no more than asked");
    assert!(frames.len() as u64 <= PERIOD_FRAMES, "a period's frames at most are kept");
    format!("ended after {} ticks, {stalls} slow frames\n{}", timings.ticks(), timings.report())
}

#[cfg(test)]
mod tests {
    use super::{parts, run, spread};
    use crate::timing::{STAGE_COUNT, Stage, Timings};

    /// The spread of a hundred times is their mean, the 99th's and the worst; none is zeros.
    #[test]
    fn a_spread_names_the_worst() {
        let mut times: Vec<u64> = (1..=100).rev().map(|n| n * 1_000_000).collect();
        assert_eq!(spread(&mut times), (50.5, 100.0, 100.0));
        assert_eq!(spread(&mut []), (0.0, 0.0, 0.0));
    }

    /// A frame's parts name only the stages that took time.
    #[test]
    fn parts_name_the_slow_stages() {
        let before = [1_000_000; STAGE_COUNT];
        let mut after = before;
        after[Stage::Input as usize] += 120_000_000;
        after[Stage::Fog as usize] += 1000;
        assert_eq!(parts(&before, &after), " input 120.0;");
    }

    /// A game whose ticks stop ends the run before the frames asked for.
    #[test]
    fn a_game_that_stands_still_ends() {
        let mut draw = |frame: u64, timings: &mut Timings| {
            timings.add_ticks(u32::from(frame < 10));
            true
        };
        let report = run(5000, false, &mut draw);
        assert!(report.starts_with("ended after 10 ticks"), "{report}");
    }
}
