//! The game clock label (`dbuicontrols` 797, "SRM Game Clock", the main game form's control
//! 108; `notes/interface.md` 9.2). F11 steps its mode (the handler at 0064a050 on the form's
//! `+0x5d8`): hidden, then the game's speed and time played, then the frame rate, then hidden
//! again. The form's update (0064fd4e, near its end) shows the label in modes 1 and 2 with its
//! text and hides it otherwise, and whenever `DAT_00918ea0` is set.

/// The label's modes, as the form's `+0x5d8` holds them; the constructor starts it at 0.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Hidden,
    /// The speed and the game time (`FormatGameClockText_005462e4`).
    Time,
    /// "Frame rate: N" (`Language.dll` 0x7674 and `"%s: %d"`), N the rasterizer's frames a
    /// second rounded up.
    FrameRate,
}

impl Mode {
    /// F11's step: 0 to 1, 1 to 2, and 2 (or anything else) to 0. The handler tests 1 first,
    /// then 2, and sets 1 for any other value; it never sees another.
    pub fn next(self) -> Mode {
        let next = match self {
            Mode::Hidden => Mode::Time,
            Mode::Time => Mode::FrameRate,
            Mode::FrameRate => Mode::Hidden,
        };
        assert_ne!(next, self, "F11 always changes the mode");
        assert!(self != Mode::FrameRate || next == Mode::Hidden, "the cycle closes");
        next
    }
}

/// The string the frame rate is shown after (`Language.dll` 0x7674).
pub const FRAME_RATE_STRING: u32 = 0x7674;

/// The milliseconds in an hour and a minute, as the original's constants hold them
/// (`_DAT_0082cb8c` 3600000.0, its reciprocal at `_DAT_0082cb88`, and `_DAT_0082793c` 60000.0).
const HOUR: f32 = 3_600_000.0;
const MINUTE: f32 = 60_000.0;

/// The time text: the game's speed with two decimals, then hours, minutes and seconds of game
/// time played (`FormatGameClockText_005462e4`). The time is the float the game keeps
/// (`DAT_00919774 + 0x94`, in milliseconds); the hours are its product with the reciprocal of
/// an hour rounded to nearest and taken down one when that rounded up, and are 0 under an
/// hour; minutes count only from a minute on; the minutes and seconds come from the time
/// truncated (`_ftol` 0053ba92) less the whole hours and minutes, divided as unsigned
/// integers. Under 100 hours they take two digits, else three.
pub fn time_text(speed: f32, milliseconds: f32) -> String {
    assert!(milliseconds >= 0.0 && milliseconds.is_finite(), "game time runs forward");
    assert!(speed > 0.0 && speed.is_finite(), "a running speed");
    let reciprocal = f32::from_bits(0x3495_217d);
    let hours = if milliseconds < HOUR {
        0u32
    } else {
        let exact = milliseconds * reciprocal;
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "positive")]
        let rounded = exact.round_ties_even() as u32;
        #[allow(clippy::cast_precision_loss, reason = "the original compares as float")]
        let over = exact < rounded as f32;
        rounded - u32::from(over)
    };
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "_ftol")]
    let whole = milliseconds as i64 as u32;
    let minutes = if milliseconds >= MINUTE {
        whole.wrapping_sub(hours.wrapping_mul(3_600_000)) / 60_000
    } else {
        0
    };
    let seconds = whole
        .wrapping_sub(minutes.wrapping_mul(60_000))
        .wrapping_sub(hours.wrapping_mul(3_600_000))
        / 1000;
    let text = if hours < 100 {
        format!("{speed:03.2} {hours:02}:{minutes:02}:{seconds:02}")
    } else {
        format!("{speed:03.2} {hours:03}:{minutes:02}:{seconds:02}")
    };
    assert!(text.is_ascii(), "digits and punctuation");
    assert!(text.len() < 64, "a short label");
    text
}

/// The frame-rate text: the language's word, a colon, and the rate rounded up (`"%s: %d"`;
/// the form's update rounds to nearest and adds one when that fell short).
pub fn frame_rate_text(word: &str, frames_per_second: f32) -> String {
    assert!(frames_per_second >= 0.0, "a rate");
    assert!(word.len() < 256, "a word, not a page");
    #[allow(clippy::cast_possible_truncation, reason = "a frame rate")]
    let rounded = frames_per_second.round_ties_even() as i32;
    #[allow(clippy::cast_precision_loss, reason = "the original compares as float")]
    let shown = rounded + i32::from((rounded as f32) < frames_per_second);
    let text = format!("{word}: {shown}");
    assert!(shown >= 0, "never negative");
    text
}

/// The frames drawn a second, counted over each whole second of real time and kept until the
/// next one ends **[port: the rasterizer's own count (`GERasterizer::GetFramesPerSecond`, the
/// screen's `+0x2d8`) is kept by code not read]**.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FrameRate {
    since_nanoseconds: u64,
    frames: u32,
    pub rate: f32,
}

impl FrameRate {
    /// Counts a frame drawn at `now` (nanoseconds of a monotonic clock).
    pub fn frame(&mut self, now: u64) {
        assert!(now >= self.since_nanoseconds, "the clock is monotonic");
        self.frames = self.frames.saturating_add(1);
        let passed = now - self.since_nanoseconds;
        if passed >= 1_000_000_000 {
            #[allow(clippy::cast_precision_loss, reason = "a rate to show")]
            let rate = f64::from(self.frames) * 1e9 / passed as f64;
            #[allow(clippy::cast_possible_truncation, reason = "a rate to show")]
            let rate = rate as f32;
            self.rate = rate;
            self.frames = 0;
            self.since_nanoseconds = now;
        }
        assert!(self.rate >= 0.0 && self.rate.is_finite(), "a rate");
        assert!(now - self.since_nanoseconds < 1_000_000_000, "within the second counted");
    }
}

#[cfg(test)]
mod tests {
    use super::{FrameRate, Mode, frame_rate_text, time_text};

    /// Sixty frames over a second give a rate of sixty.
    #[test]
    fn frames_are_counted_by_the_second() {
        let mut rate = FrameRate::default();
        for frame in 1..=60u64 {
            rate.frame(frame * 1_000_000_000 / 60);
        }
        assert!((rate.rate - 60.0).abs() < 0.01, "{}", rate.rate);
    }

    /// F11 steps hidden, time, frame rate and back to hidden, as 0064a050 steps `+0x5d8`.
    #[test]
    fn f11_cycles_three_modes() {
        assert_eq!(Mode::default(), Mode::Hidden, "the constructor's 0");
        assert_eq!(Mode::Hidden.next(), Mode::Time);
        assert_eq!(Mode::Time.next(), Mode::FrameRate);
        assert_eq!(Mode::FrameRate.next(), Mode::Hidden);
    }

    /// The time text formats as `"%03.2f %02d:%02d:%02d"`: speed with two decimals, then the
    /// hours, minutes and seconds; minutes start at a minute and hours at an hour; past 99
    /// hours the hours take three digits.
    #[test]
    fn the_time_text_is_the_originals() {
        assert_eq!(time_text(1.0, 0.0), "1.00 00:00:00");
        assert_eq!(time_text(1.5, 59_999.0), "1.50 00:00:59");
        assert_eq!(time_text(2.5, 61_000.0), "2.50 00:01:01");
        assert_eq!(time_text(1.0, 3_599_950.0), "1.00 00:59:59");
        assert_eq!(time_text(1.0, 3_600_000.0), "1.00 01:00:00");
        // 1 h 59 min 59 s: the reciprocal's product rounds to 2 and is taken back to 1.
        assert_eq!(time_text(0.5, 7_199_000.0), "0.50 01:59:59");
        assert_eq!(time_text(1.0, 360_000_000.0), "1.00 100:00:00");
    }

    /// The frame rate is rounded up, after the word and a colon.
    #[test]
    fn the_frame_rate_rounds_up() {
        assert_eq!(frame_rate_text("Frame Rate", 59.2), "Frame Rate: 60");
        assert_eq!(frame_rate_text("Frame Rate", 60.0), "Frame Rate: 60");
        assert_eq!(frame_rate_text("Frame Rate", 29.7), "Frame Rate: 30");
    }
}
