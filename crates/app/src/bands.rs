//! How a frame drawn in software is cut into horizontal bands, one for each worker thread
//! (`crate::scene`).
//!
//! The frame is done when its slowest band is, and a screen's rows are not alike: equal bands
//! left the slowest a third to a half dearer than the mean (Waterloo, eight threads: 23.2 ms
//! against 16.6 at 800 x 600, 61.6 against 40.2 at 1080p). So each frame moves the cuts toward
//! where the last frame's times say every band costs the same. Only the cuts follow the clock,
//! never the pixels: a frame is the same however it is cut
//! (`scene::tests::strips_draw_the_same_frame`).

/// The most bands a frame is cut into.
pub const BANDS_MAX: usize = 8;
/// The fewest rows a band keeps, so each goes on being measured.
const ROWS_MIN: u32 = 8;

/// The rows of each band, from the top; they add up to the frame's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bands {
    rows: [u32; BANDS_MAX],
    count: usize,
}

impl Bands {
    /// `height` rows in `count` equal bands, the last ones shorter or empty.
    pub fn even(count: usize, height: u32) -> Bands {
        assert!((1..=BANDS_MAX).contains(&count), "a few bands");
        let most = height.div_ceil(u32::try_from(count).expect("a few")).max(1);
        let mut left = height;
        let mut bands = Bands { rows: [0; BANDS_MAX], count };
        for rows in &mut bands.rows[..count] {
            *rows = most.min(left);
            left -= *rows;
        }
        assert_eq!(bands.height(), height, "the bands cover the frame");
        bands
    }

    /// The rows of each band.
    pub fn rows(&self) -> &[u32] {
        assert!((1..=BANDS_MAX).contains(&self.count), "a few bands");
        assert!(self.rows[self.count - 1] <= self.height(), "a part of the frame");
        &self.rows[..self.count]
    }

    /// The rows of all the bands together.
    pub fn height(&self) -> u32 {
        assert!(self.count <= BANDS_MAX, "a few bands");
        let height = self.rows[..self.count].iter().sum();
        assert!(height >= self.rows[0], "the first is a part");
        height
    }

    /// Moves each cut halfway from where it is to where `times`, what each band just took,
    /// would have every band take the same: within a band every row is taken to cost alike.
    /// Nothing moves when the bands took the same, for a frame too low to cut finer, or with a
    /// band unmeasured.
    pub fn balance(&mut self, times: &[u64]) {
        assert_eq!(times.len(), self.count, "a time a band");
        let (height, before) = (self.height(), *self);
        let count = u32::try_from(self.count).expect("a few");
        if count < 2 || times.contains(&0) || self.rows().iter().any(|r| *r < ROWS_MIN) {
            return;
        }
        let share = times.iter().sum::<u64>() as f64 / f64::from(count);
        // The band the wanted cut falls in, the rows above that band and the time they took.
        let (mut band, mut above, mut spent) = (0usize, 0u32, 0.0f64);
        let (mut old, mut top) = (0u32, 0u32);
        for cut in 1..count {
            let wanted = share * f64::from(cut);
            while band + 1 < self.count && spent + times[band] as f64 <= wanted {
                spent += times[band] as f64;
                above += before.rows[band];
                band += 1;
            }
            let into = ((wanted - spent) / times[band] as f64).clamp(0.0, 1.0);
            let ideal = f64::from(above) + into * f64::from(before.rows[band]);
            let at = cut as usize - 1;
            old += before.rows[at];
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "a row")]
            let moved = ((ideal + f64::from(old)) / 2.0).round() as u32;
            let placed = moved.clamp(top + ROWS_MIN, height - (count - cut) * ROWS_MIN);
            self.rows[at] = placed - top;
            top = placed;
        }
        self.rows[self.count - 1] = height - top;
        assert_eq!(self.height(), height, "the bands cover the frame");
        assert!(self.rows().iter().all(|r| *r >= ROWS_MIN), "every band keeps rows");
    }
}

#[cfg(test)]
mod tests {
    use super::{BANDS_MAX, Bands, ROWS_MIN};

    /// Even bands cover the frame, the last shorter, and empty where a frame is too low.
    #[test]
    fn even_bands_cover_the_frame() {
        assert_eq!(Bands::even(8, 600).rows(), [75; 8]);
        assert_eq!(Bands::even(3, 100).rows(), [34, 34, 32]);
        assert_eq!(Bands::even(4, 2).rows(), [1, 1, 0, 0]);
    }

    /// Over a frame whose rows cost unlike, each band with a cost of its own besides, the bands
    /// settle on times within a few hundredths of one another, whatever they started at, and
    /// keep covering the frame.
    #[test]
    fn the_bands_settle_on_equal_times() {
        let cost = |row: u32| if row < 300 { 10u64 } else { 10 + u64::from(row - 300) };
        let mut bands = Bands::even(BANDS_MAX, 600);
        let times = |bands: &Bands| -> Vec<u64> {
            let mut top = 0;
            let band = |rows: &u32| {
                top += rows;
                4_000 + (top - rows..top).map(cost).sum::<u64>()
            };
            bands.rows().iter().map(band).collect()
        };
        let spread = |times: &[u64]| {
            let mean = times.iter().sum::<u64>() as f64 / times.len() as f64;
            *times.iter().max().unwrap() as f64 / mean
        };
        assert!(spread(&times(&bands)) > 1.8, "equal bands are far from equal times");
        for _ in 0..40 {
            let measured = times(&bands);
            bands.balance(&measured);
            assert_eq!(bands.height(), 600, "the whole frame");
        }
        assert!(spread(&times(&bands)) < 1.05, "{:?}", times(&bands));
    }

    /// Wild times (a thread held up for a whole frame) never take a band below its fewest
    /// rows, and a band unmeasured or a frame too low leaves the cuts alone.
    #[test]
    fn wild_times_keep_every_band() {
        let mut bands = Bands::even(4, 100);
        for at in 0..200usize {
            let mut times = [1u64; 4];
            times[at % 4] = u64::MAX / 8;
            bands.balance(&times);
            assert!(bands.rows().iter().all(|r| *r >= ROWS_MIN), "{bands:?}");
            assert_eq!(bands.height(), 100, "{bands:?}");
        }
        let before = bands;
        bands.balance(&[5, 0, 5, 5]);
        assert_eq!(bands, before, "unmeasured");
        let mut low = Bands::even(4, 10);
        low.balance(&[9, 1, 1, 1]);
        assert_eq!(low, Bands::even(4, 10), "too low");
    }
}
