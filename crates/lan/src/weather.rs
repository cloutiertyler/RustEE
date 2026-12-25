//! Bad weather for tests: a seeded loss, repeat and late delivery of the game's datagrams as they
//! are sent, and a clock the test tells, so that an hour of a LAN game plays in minutes and the
//! same seed gives the same trouble. No game uses it: a socket without weather sends at once and
//! reads the machine's clock.

/// The most datagrams held back at once.
const HELD_MAX: usize = 256;

/// What happens to each datagram a socket sends, in percent, and the game's time.
#[derive(Clone, Debug)]
pub struct Weather {
    state: u64,
    pub lost: u32,
    pub repeated: u32,
    /// Held back for up to [`Weather::longest_ms`], so later ones overtake it.
    pub late: u32,
    pub longest_ms: u32,
    /// Nothing is sent or heard at all: the cable is out.
    pub cut: bool,
    /// The milliseconds the test says have passed since the socket was last asked.
    pub elapsed_ms: u32,
    held: Vec<(u32, std::net::SocketAddr, Vec<u8>)>,
}

impl Weather {
    /// Clear weather from `seed`.
    pub fn new(seed: u64) -> Weather {
        let weather = Weather {
            state: seed ^ 0x9e37_79b9_7f4a_7c15,
            lost: 0,
            repeated: 0,
            late: 0,
            longest_ms: 100,
            cut: false,
            elapsed_ms: 0,
            held: Vec::new(),
        };
        assert!(weather.held.is_empty(), "nothing held");
        assert!(!weather.cut, "plugged in");
        weather
    }

    /// A draw below `bound` (a splitmix64 step).
    fn below(&mut self, bound: u32) -> u32 {
        assert!(bound > 0, "something to draw");
        self.state = self.state.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut mixed = self.state;
        mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        let drawn = u32::try_from((mixed >> 32) % u64::from(bound)).expect("below a u32");
        assert!(drawn < bound, "below the bound");
        drawn
    }

    /// How many copies of `datagram` for `target` go out now; a late one is kept for
    /// [`Weather::due`].
    pub fn copies(&mut self, target: std::net::SocketAddr, datagram: &[u8]) -> u32 {
        assert!(self.lost <= 100 && self.repeated <= 100 && self.late <= 100, "percentages");
        if self.cut || self.below(100) < self.lost {
            return 0;
        }
        if self.below(100) < self.late && self.held.len() < HELD_MAX {
            let wait = self.below(self.longest_ms.max(1)) + 1;
            self.held.push((wait, target, datagram.to_vec()));
            assert!(self.held.len() <= HELD_MAX, "bounded");
            return 0;
        }
        1 + u32::from(self.below(100) < self.repeated)
    }

    /// The test's time passes: the milliseconds since the last call, and what was held back and
    /// is now due.
    pub fn due(&mut self) -> (u32, Vec<(std::net::SocketAddr, Vec<u8>)>) {
        let elapsed = std::mem::take(&mut self.elapsed_ms);
        let before = self.held.len();
        let (mut due, mut held) = (Vec::new(), Vec::new());
        for (wait, target, datagram) in self.held.drain(..) {
            if wait > elapsed {
                held.push((wait - elapsed, target, datagram));
            } else if !self.cut {
                due.push((target, datagram));
            }
        }
        self.held = held;
        assert!(self.held.len() + due.len() <= before, "nothing made up");
        assert_eq!(self.elapsed_ms, 0, "told once");
        (elapsed, due)
    }
}

#[cfg(test)]
mod tests {
    use super::Weather;

    /// The same seed gives the same trouble; a late datagram comes once its time has passed,
    /// and a cut cable sends nothing.
    #[test]
    fn the_same_seed_gives_the_same_weather() {
        let target = "127.0.0.1:9".parse().unwrap();
        let play = |seed| {
            let mut weather = Weather::new(seed);
            (weather.lost, weather.repeated, weather.late) = (20, 20, 20);
            let sent: Vec<u32> = (0..200u8).map(|b| weather.copies(target, &[b; 4])).collect();
            weather.elapsed_ms = 100;
            let (elapsed, due) = weather.due();
            assert_eq!(elapsed, 100);
            (sent, due)
        };
        let (sent, due) = play(7);
        assert_eq!((sent.clone(), due.clone()), play(7));
        assert_ne!(sent, play(8).0);
        assert!(sent.contains(&0) && sent.contains(&1) && sent.contains(&2));
        assert!(!due.is_empty(), "the late ones, all within 100 ms");
        let mut cut = Weather::new(7);
        cut.cut = true;
        assert_eq!(cut.copies(target, &[1; 4]), 0);
    }
}
