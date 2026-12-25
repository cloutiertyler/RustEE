//! Where a frame's time goes: each stage of the frame the app draws, timed with the monotonic
//! clock and averaged over frames. `cargo bench-frame` prints it once for a headless run;
//! `EE_FRAME_TIMES=1` makes the windowed game print it to the console every
//! [`LIVE_FRAMES`] frames. Timing is off by default and costs nothing then.

use std::cell::RefCell;
use std::time::Instant;

use game::probe::{SECTION_COUNT, Section};

/// The stages of a frame, in the order the frame runs them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    /// The person's input acted on: selection, orders, forms.
    Input,
    /// The simulation's ticks due this frame, with the computer players.
    Simulation,
    /// The units to draw, picked from the world.
    Units,
    /// Fire, smoke and explosions fed from the world.
    Effects,
    /// The units' and the game's sounds.
    Sounds,
    /// The terrain's tints darkened by the fog of war.
    Fog,
    /// The colour and depth cleared and the strips drawn (the wall time of all strips).
    Draw,
    /// The outlines, the panels, the minimap and any open form: drawn in software, or with
    /// OpenGL recorded as quads (drawn in the present stage).
    Overlay,
    /// The help string and the game's pointer.
    Pointer,
    /// The frame handed to the window; with OpenGL, the interface's quads and the pointer
    /// drawn over the scene first.
    Present,
}

/// How many stages there are.
pub const STAGE_COUNT: usize = 10;
const _: () = assert!(Stage::Present as usize + 1 == STAGE_COUNT, "every stage counted");

/// The stages' names, as the report prints them.
pub const NAMES: [&str; STAGE_COUNT] = [
    "input",
    "simulation",
    "units",
    "effects feed",
    "sounds",
    "fog",
    "draw (strips)",
    "overlay",
    "pointer",
    "present",
];

/// The parts of a strip's drawing, each the slowest strip's time.
pub const PART_COUNT: usize = 4;
const PART_NAMES: [&str; PART_COUNT] = ["terrain", "water", "units", "effects"];

/// The windowed game prints its timings every this many frames.
pub const LIVE_FRAMES: u64 = 120;
const _: () = assert!(LIVE_FRAMES > 0, "a report now and then");

/// Accumulated stage times over frames, or nothing when timing is off.
pub struct Timings {
    on: bool,
    at: Instant,
    frame_start: Instant,
    totals: [u64; STAGE_COUNT],
    parts: [u64; PART_COUNT],
    frame_total: u64,
    frame_max: u64,
    /// The fastest frame, which a loaded machine's other work disturbs least.
    frame_min: u64,
    frames: u64,
    ticks: u64,
    /// The GPU's own time for the frames it timed (`crate::scene::Frame::gpu_nanoseconds`), and
    /// how many.
    gpu: u64,
    gpu_frames: u64,
    /// Whether the ticks are timed by section too (`--sections`, [`section_probe`]).
    sections: bool,
}

impl Timings {
    /// Timings, kept only when `on`.
    pub fn new(on: bool) -> Timings {
        let now = Instant::now();
        let timings = Timings {
            on,
            at: now,
            frame_start: now,
            totals: [0; STAGE_COUNT],
            parts: [0; PART_COUNT],
            frame_total: 0,
            frame_max: 0,
            frame_min: u64::MAX,
            frames: 0,
            ticks: 0,
            gpu: 0,
            gpu_frames: 0,
            sections: false,
        };
        assert_eq!(timings.frames, 0, "no frames yet");
        assert!(timings.totals.iter().all(|t| *t == 0), "nothing timed yet");
        timings
    }

    /// Whether `EE_FRAME_TIMES` asks the windowed game to print its timings.
    pub fn asked() -> bool {
        let asked = std::env::var_os("EE_FRAME_TIMES").is_some_and(|v| !v.is_empty() && v != "0");
        assert!(!asked || std::env::var_os("EE_FRAME_TIMES").is_some(), "asked by the variable");
        assert!(!asked || std::env::var_os("EE_FRAME_TIMES").is_some_and(|v| v != "0"), "not 0");
        asked
    }

    pub fn on(&self) -> bool {
        assert!(self.on || self.frames == 0, "timings that are off count no frames");
        assert!(self.on || self.ticks == 0, "and no ticks");
        self.on
    }

    /// Starts a frame: the next lap is timed from now.
    pub fn begin_frame(&mut self) {
        if !self.on {
            return;
        }
        self.at = Instant::now();
        self.frame_start = self.at;
        assert!(self.frame_start <= Instant::now(), "the clock runs forward");
        assert_eq!(self.at, self.frame_start, "the first lap starts with the frame");
    }

    /// Charges the time since the last lap (or the frame's start) to `stage`.
    pub fn lap(&mut self, stage: Stage) {
        if !self.on {
            return;
        }
        let now = Instant::now();
        let nanoseconds = u64::try_from((now - self.at).as_nanos()).unwrap_or(u64::MAX);
        let slot = &mut self.totals[stage as usize];
        *slot = slot.saturating_add(nanoseconds);
        self.at = now;
        assert!((stage as usize) < STAGE_COUNT, "a stage");
        assert!(self.at >= self.frame_start, "a lap within the frame");
        assert!(self.totals[stage as usize] >= nanoseconds, "the lap is counted");
    }

    /// Adds the strips' parts of the frame's drawing, each the slowest strip's, in nanoseconds.
    pub fn add_parts(&mut self, parts: [u64; PART_COUNT]) {
        if !self.on {
            return;
        }
        for (total, part) in self.parts.iter_mut().zip(parts) {
            *total = total.saturating_add(part);
        }
        assert!(self.parts.len() == PART_COUNT, "the four parts");
        assert!(self.parts.iter().zip(parts).all(|(t, p)| *t >= p), "each part counted");
    }

    /// Charges the time since the last lap to the drawing, with its strips' `parts`.
    pub fn drawn(&mut self, parts: [u64; PART_COUNT]) {
        let before = self.totals[Stage::Draw as usize];
        self.lap(Stage::Draw);
        self.add_parts(parts);
        assert!(self.totals[Stage::Draw as usize] >= before, "time only adds up");
    }

    /// Adds a frame's time on the GPU's own clock.
    pub fn add_gpu(&mut self, nanoseconds: u64) {
        if !self.on {
            return;
        }
        self.gpu = self.gpu.saturating_add(nanoseconds);
        self.gpu_frames += 1;
        assert!(self.gpu >= nanoseconds, "the frame is counted");
        assert!(self.gpu_frames > 0, "a frame timed");
    }

    /// Counts the simulation ticks a frame ran.
    pub fn add_ticks(&mut self, ticks: u32) {
        let before = self.ticks;
        if self.on {
            self.ticks = self.ticks.saturating_add(u64::from(ticks));
        }
        assert!(self.ticks >= before, "ticks only add up");
        assert!(self.on || self.ticks == 0, "off counts nothing");
        assert!(!self.on || self.ticks - before == u64::from(ticks) || self.ticks == u64::MAX);
    }

    /// Every stage's time so far, in nanoseconds (`crate::endurance` takes a frame's from two).
    pub fn totals(&self) -> &[u64; STAGE_COUNT] {
        assert!(self.on || self.totals.iter().all(|t| *t == 0), "off keeps nothing");
        assert!(self.totals.len() == NAMES.len(), "a name a stage");
        &self.totals
    }

    /// The simulation's ticks counted so far.
    pub fn ticks(&self) -> u64 {
        assert!(self.on || self.ticks == 0, "off counts nothing");
        assert!(self.ticks < u64::MAX, "a game's ticks");
        self.ticks
    }

    /// Ends a frame: its whole time is counted.
    pub fn end_frame(&mut self) {
        if !self.on {
            return;
        }
        let whole = u64::try_from(self.frame_start.elapsed().as_nanos()).unwrap_or(u64::MAX);
        self.frame_total = self.frame_total.saturating_add(whole);
        self.frame_max = self.frame_max.max(whole);
        self.frame_min = self.frame_min.min(whole);
        self.frames += 1;
        assert!(self.frames > 0, "a frame counted");
        assert!(self.frame_max <= self.frame_total, "the slowest frame is one of them");
    }

    pub fn frames(&self) -> u64 {
        assert!(self.on || self.frames == 0, "off counts no frames");
        assert!(self.frame_max <= self.frame_total, "the slowest frame is one of them");
        self.frames
    }

    /// Forgets the frames so far (after warming up, or after a live report), and the ticks'
    /// sections.
    pub fn reset(&mut self) {
        let (on, sections) = (self.on, self.sections);
        *self = Timings::new(on);
        self.sections = sections;
        CLOCK.with(|c| *c.borrow_mut() = Clock::new());
        assert_eq!(self.frames, 0, "forgotten");
        assert_eq!(self.on, on, "still as asked");
    }

    /// The same timings, the ticks also timed by section of the world's tick when `sections`
    /// (`--sections`): the world is given [`section_probe`], which costs a clock reading on
    /// entering and leaving each, so the simulation's own figure grows with it.
    pub fn with_sections(mut self, sections: bool) -> Timings {
        self.sections = sections && self.on;
        assert!(!self.sections || self.on, "sections are timed only with the frame");
        assert!(self.sections == (sections && self.on), "as asked");
        self
    }

    /// Whether the ticks are timed by section.
    pub fn sections(&self) -> bool {
        assert!(!self.sections || self.on, "sections are timed only with the frame");
        self.sections
    }

    /// The average milliseconds a frame of each stage and part, the frame's whole time and the
    /// slowest frame's, and the ticks run.
    pub fn report(&self) -> String {
        use core::fmt::Write as _;
        assert!(self.on, "a report of timings kept");
        let frames = self.frames.max(1);
        #[allow(clippy::cast_precision_loss, reason = "a report")]
        let ms = |nanoseconds: u64| nanoseconds as f64 / frames as f64 / 1.0e6;
        let mut text = String::new();
        let _ = writeln!(text, "{} frames, {} simulation ticks", self.frames, self.ticks);
        for (name, total) in NAMES.iter().zip(self.totals) {
            let _ = writeln!(text, "  {name:<16} {:>8.2} ms", ms(total));
        }
        for (name, total) in PART_NAMES.iter().zip(self.parts) {
            let _ = writeln!(text, "    {name:<14} {:>8.2} ms (slowest strip)", ms(total));
        }
        let whole = ms(self.frame_total);
        #[allow(clippy::cast_precision_loss, reason = "a report")]
        let (slowest, fastest) = (self.frame_max as f64 / 1.0e6, self.frame_min as f64 / 1.0e6);
        let _ = write!(
            text,
            "  {:<16} {whole:>8.2} ms a frame ({fastest:.2} fastest, {slowest:.2} slowest)",
            "frame"
        );
        if self.gpu_frames > 0 {
            #[allow(clippy::cast_precision_loss, reason = "a report")]
            let gpu = self.gpu as f64 / self.gpu_frames as f64 / 1.0e6;
            let _ = write!(text, "\n  {:<16} {gpu:>8.2} ms a frame on its own clock", "gpu");
        }
        if self.sections {
            let _ = write!(text, "\n{}", sections_report(self.ticks));
        }
        assert!(!text.is_empty(), "something to print");
        let lines = STAGE_COUNT
            + PART_COUNT
            + 2
            + usize::from(self.gpu_frames > 0)
            + usize::from(self.sections) * SECTION_LINES;
        assert!(text.lines().count() == lines, "a line a stage");
        text
    }
}

/// The lines the sections' report takes: one a section, and the rest.
const SECTION_LINES: usize = SECTION_COUNT + 1;

/// Exclusive time a section of the world's tick, kept by [`section_probe`]: the sections
/// entered and not yet left, the time of the last mark, the time charged to each, and to none
/// (`rest`: the tick's own work outside every section) while a tick runs.
struct Clock {
    stack: [Section; SECTION_DEPTH_MAX],
    depth: usize,
    last: Instant,
    running: bool,
    spent: [u64; SECTION_COUNT],
    rest: u64,
}

/// How deeply sections nest at most: each is entered once in a turn, inside a few others.
const SECTION_DEPTH_MAX: usize = 32;
const _: () = assert!(SECTION_DEPTH_MAX > SECTION_COUNT, "every section open at once fits");

thread_local! {
    static CLOCK: RefCell<Clock> = RefCell::new(Clock::new());
}

impl Clock {
    fn new() -> Clock {
        let clock = Clock {
            stack: [Section::Units; SECTION_DEPTH_MAX],
            depth: 0,
            last: Instant::now(),
            running: false,
            spent: [0; SECTION_COUNT],
            rest: 0,
        };
        assert!(clock.spent.iter().all(|s| *s == 0), "nothing charged yet");
        assert!(!clock.running && clock.depth == 0, "outside every tick");
        clock
    }

    /// Charges the time since the last mark to the innermost open section, or to the rest.
    fn charge(&mut self, now: Instant) {
        assert!(self.depth <= self.stack.len(), "a bounded stack");
        let elapsed = u64::try_from(now.saturating_duration_since(self.last).as_nanos());
        let elapsed = elapsed.unwrap_or(u64::MAX);
        match self.depth {
            0 => self.rest = self.rest.saturating_add(elapsed),
            depth => {
                let slot = &mut self.spent[self.stack[depth - 1].index()];
                *slot = slot.saturating_add(elapsed);
            }
        }
        self.last = now;
        assert!(self.last >= now, "the clock moves on");
    }
}

/// The probe the world is given with `--sections` (`World::set_probe`): told on entering and
/// leaving each section of a tick, it charges the time between marks to the innermost section.
pub fn section_probe(section: Section, enter: bool) {
    let now = Instant::now();
    CLOCK.with(|clock| {
        let mut clock = clock.borrow_mut();
        clock.charge(now);
        if enter {
            let depth = clock.depth;
            assert!(depth < clock.stack.len(), "sections nest shallowly");
            clock.stack[depth] = section;
            clock.depth += 1;
        } else {
            assert!(clock.depth > 0, "a section left was entered");
            assert_eq!(clock.stack[clock.depth - 1], section, "sections nest");
            clock.depth -= 1;
        }
    });
}

/// Starts (`true`) or ends the time the frame's ticks run, which their sections share: time
/// between marks outside every section is the rest's only while they run.
pub fn ticks_running(running: bool) {
    let now = Instant::now();
    CLOCK.with(|clock| {
        let mut clock = clock.borrow_mut();
        assert_eq!(clock.depth, 0, "between ticks, no section is open");
        assert_ne!(clock.running, running, "started and ended in turn");
        if running {
            clock.last = now;
        } else {
            clock.charge(now);
        }
        clock.running = running;
    });
}

/// Each section's time so far, in nanoseconds: zeros unless the ticks are timed by section.
pub fn sections_spent() -> [u64; SECTION_COUNT] {
    let spent = CLOCK.with(|c| c.borrow().spent);
    assert!(spent.len() == Section::ALL.len(), "a time a section");
    assert!(spent.iter().all(|s| *s < u64::MAX), "shorter than centuries");
    spent
}

/// Each section's name with the time it took since `before` ([`sections_spent`]).
pub fn sections_since(before: &[u64; SECTION_COUNT]) -> Vec<(String, u64)> {
    let now = sections_spent();
    assert!(now.iter().zip(before).all(|(n, b)| n >= b), "time only adds up");
    let since = |s: &Section| now[s.index()] - before[s.index()];
    let named: Vec<(String, u64)> =
        Section::ALL.iter().map(|s| (format!("{s:?}").to_lowercase(), since(s))).collect();
    assert_eq!(named.len(), SECTION_COUNT, "every section");
    named
}

/// Each section's milliseconds a tick over `ticks`, and the rest's.
fn sections_report(ticks: u64) -> String {
    use core::fmt::Write as _;
    let (spent, rest) = CLOCK.with(|c| (c.borrow().spent, c.borrow().rest));
    #[allow(clippy::cast_precision_loss, reason = "a report")]
    let ms = |nanoseconds: u64| nanoseconds as f64 / ticks.max(1) as f64 / 1.0e6;
    let mut text = String::new();
    for section in Section::ALL {
        let name = format!("{section:?}").to_lowercase();
        let _ = writeln!(text, "    tick {name:<11} {:>8.2} ms a tick", ms(spent[section.index()]));
    }
    let _ = write!(text, "    tick {:<11} {:>8.2} ms a tick", "rest", ms(rest));
    assert_eq!(text.lines().count(), SECTION_LINES, "a line a section and the rest");
    assert!(text.starts_with("    tick "), "indented under the frame");
    text
}

/// Times `run`, in nanoseconds, with its result.
pub fn timed<T>(run: impl FnOnce() -> T) -> (T, u64) {
    let start = Instant::now();
    let result = run();
    let nanoseconds = u64::try_from(start.elapsed().as_nanos()).unwrap_or(u64::MAX);
    assert!(start <= Instant::now(), "the clock runs forward");
    assert!(nanoseconds < u64::MAX, "a run shorter than centuries");
    (result, nanoseconds)
}

#[cfg(test)]
mod tests {
    use super::{Stage, Timings};

    /// Timings that are off keep nothing; timings that are on count each frame and every stage
    /// line appears in the report.
    #[test]
    fn timings_count_frames_and_stages() {
        let mut off = Timings::new(false);
        off.begin_frame();
        off.lap(Stage::Draw);
        off.end_frame();
        assert_eq!(off.frames(), 0, "off keeps nothing");
        let mut on = Timings::new(true);
        for _ in 0..3 {
            on.begin_frame();
            on.lap(Stage::Simulation);
            on.add_ticks(1);
            on.lap(Stage::Draw);
            on.end_frame();
        }
        assert_eq!(on.frames(), 3);
        let report = on.report();
        assert!(report.starts_with("3 frames, 3 simulation ticks"), "{report}");
        assert!(report.contains("draw (strips)") && report.contains("present"), "{report}");
        on.reset();
        assert_eq!(on.frames(), 0, "forgotten");
    }
}
