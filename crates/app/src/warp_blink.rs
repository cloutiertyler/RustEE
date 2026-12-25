//! Time Warp's blink (`notes/calamities.md` 4.9): from its first graphic's end until the
//! calamity ends, its unit is drawn tinted, its colour swapped between purple and black.
//!
//! `EECCTimeWarp::Update` (004ad00d) sets the unit's tint flag (`+0x33d`) in the tick whose
//! elapsed time (`+0x68`) crosses the class's `+0x44` (the first graphic's lifetime,
//! `InitializeFromData` 004aca28). From then on, every tick counts the instance's `+0x5c` down
//! by the tick's milliseconds; at 0 or below (`DAT_00824e64`) the unit's colour (`+0x1ac`) turns
//! black (`008cf8d8`, zeros) when it is purple and purple (`008cf8e8`: 0.484375, 0, 0.734375; the static
//! initializers 004ac79e and 004ac7d2 set both) otherwise (`FUN_004ad296`), and the countdown starts
//! again at a tenth of the class's `+0x48` (`DAT_008254f0`), a fortieth (`DAT_00825534`) once
//! the elapsed time is past half of it (`DAT_00824ad0`): with the data's 3000 ms, 300 ms and then
//! 75 ms. `End` (004ac93d) clears the flag. The tint is drawn as the gate placer's is
//! (`view::model::tint_fog`). The port replays the countdown from the calamity's elapsed time at
//! the world's present tick length, which is the original's unless the speed changed during the
//! warp **[port]**.

/// The purple of the blink (`008cf8e8`).
pub const PURPLE: [f32; 3] = [0.484_375, 0.0, 0.734_375];
/// The black of the blink (`008cf8d8`).
pub const BLACK: [f32; 3] = [0.0; 3];
/// The longest warp replayed, in ticks (the data's is 1800).
const TICKS_MAX: u32 = 1 << 16;

/// The colour a warped unit is tinted in after `elapsed` milliseconds of its calamity, ticks of
/// `step` milliseconds, its blink from `start` (`+0x44`) with the class's `wait` (`+0x48`); none
/// before the blink starts.
pub fn colour(elapsed: u32, (start, wait): (u32, u32), step: u32) -> Option<[f32; 3]> {
    if step == 0 || elapsed < start {
        return None;
    }
    #[allow(clippy::cast_precision_loss, reason = "milliseconds of a calamity")]
    let (wait_f, step_f) = (wait as f32, step as f32);
    let (mut at, mut countdown, mut flagged) = (0u32, 0.0f32, false);
    let mut colour: Option<[f32; 3]> = None;
    for _ in 0..TICKS_MAX {
        if at >= elapsed {
            break;
        }
        at = at.saturating_add(step);
        flagged |= at - step < start && start <= at;
        if !flagged {
            continue;
        }
        countdown -= step_f;
        if countdown <= 0.0 {
            colour = Some(if colour == Some(PURPLE) { BLACK } else { PURPLE });
            #[allow(clippy::cast_precision_loss, reason = "milliseconds of a calamity")]
            let past_half = wait_f * 0.5 < at as f32;
            countdown = wait_f * if past_half { 0.025 } else { 0.1 };
        }
    }
    assert!(colour.is_none() || flagged, "a colour only once blinking");
    assert!(countdown.is_finite(), "a countdown");
    colour
}

/// Tints every placed unit of `live` that a Time Warp in `world` blinks, its class's first
/// graphic's lifetime from `first_lifetime`. Returns how many.
pub fn tint(
    world: &game::world::World<'_>,
    first_lifetime: &dyn Fn(u8) -> Option<u32>,
    live: &mut [crate::scene::Placed],
) -> usize {
    let mut tinted = 0;
    let step = world.step_milliseconds();
    for calamity in world.calamities().iter().filter(|c| !c.ended) {
        let Some(class) = world.calamity_class(calamity.class) else { continue };
        if class.kind != game::calamity::KIND_TIME_WARP {
            continue;
        }
        let Some(&unit) = calamity.afflicted().first() else { continue };
        let start = first_lifetime(calamity.class).unwrap_or(0);
        let Some(shade) =
            colour(calamity.elapsed_milliseconds(), (start, class.wait_milliseconds), step)
        else {
            continue;
        };
        for placed in live.iter_mut().filter(|p| p.unit == unit) {
            placed.tint = Some(shade);
            tinted += 1;
        }
    }
    assert!(tinted <= live.len(), "each placed unit once");
    assert!(step > 0 || tinted == 0, "ticks have a length");
    tinted
}

#[cfg(test)]
mod tests {
    use super::{BLACK, PURPLE, colour};

    /// Nothing before the first graphic ends; purple in the tick that crosses it, then black
    /// 300 ms on (a tenth of 3000), purple 300 ms after, and once past 1500 ms the swaps come
    /// every 75 ms.
    #[test]
    fn the_blink_swaps_faster_past_half_the_wait() {
        let blink = |elapsed| colour(elapsed, (500, 3000), 50);
        assert_eq!(blink(450), None);
        assert_eq!(blink(500), Some(PURPLE));
        assert_eq!(blink(750), Some(PURPLE));
        assert_eq!(blink(800), Some(BLACK));
        assert_eq!(blink(1100), Some(PURPLE));
        // Swaps at 1400 (black, then 300 more), 1700 (purple, past half: 75 more), 1800 (black).
        assert_eq!(blink(1700), Some(PURPLE));
        assert_eq!(blink(1750), Some(PURPLE));
        assert_eq!(blink(1800), Some(BLACK));
        assert_eq!(colour(100, (0, 3000), 0), None, "no ticks, no blink");
    }
}
