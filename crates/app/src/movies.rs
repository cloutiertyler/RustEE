//! The movies (`notes/movies.md`): the logos and intro at start, as `PlayIntroMovies_00538867`
//! plays them, and a briefing's movie, as the Movie button plays it
//! (`EEUIESIEMovie::ProcessEvent` 005d717b). A movie keeps its own clock, the file's frame rate,
//! as `DX7Movie::PlayBink` does with `BinkWait`; its sound plays alongside from the first frame;
//! its picture fills the frame (`DX7Movie::RenderFrame` stretches the texture over the screen,
//! which the intro sets to 640 by 480). Escape, Space or a mouse button ends the movie at once
//! (DirectInput keys 1 and 0x39 and the mouse's button entry, polled each pass); each movie of
//! the intro is skipped alone.
//!
//! Decoding is `bink`'s; the decoder's memory is taken from a pool the process keeps, so a
//! movie's state can live in the frame loop without borrowing.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// The intro's movies in the order `PlayIntroMovies_00538867` lists them (strings 008aa9b8,
/// 008aa9a8 and 008aa990).
pub const INTRO: [&str; 3] = ["Sierra.bik", "SSSI.bik", "Empire Earth.bik"];
/// The largest movie file read: the install's largest is 14 MB.
const FILE_BYTES_MAX: u64 = 256 << 20;
/// Decoding catches up at most this many frames a display frame, so a stall cannot freeze it.
const CATCH_UP_MAX: u32 = 8;
/// Audio queued ahead of the output: a quarter of a second of stereo, so a slow frame does not
/// leave it to run dry (as the speaker's queue). The picture keeps to the wall clock and the
/// sound to the output's own pace from its first sample, so how far ahead it is queued does
/// not move one against the other.
const AHEAD: usize = (crate::speaker::RATE as usize / 4) * 2;
const _: () = assert!(AHEAD % 2 == 0, "whole stereo frames");
/// The snapshot id a GPU frame keeps the movie's picture under.
const SNAPSHOT_ID: u64 = 0x4249_4b00;

/// Decoder memory, kept for the next movie once one ends: leaked once, never freed.
static POOL: Mutex<Vec<&'static mut [u8]>> = Mutex::new(Vec::new());

/// Memory for a decoder of any movie the crate accepts.
fn memory() -> &'static mut [u8] {
    let bytes = bink::video::Decoder::memory_bytes(bink::WIDTH_MAX, bink::HEIGHT_MAX) as usize;
    let pooled = POOL.lock().ok().and_then(|mut pool| pool.pop());
    let memory = pooled.unwrap_or_else(|| Box::leak(vec![0u8; bytes].into_boxed_slice()));
    assert!(memory.len() >= bytes, "large enough for the largest movie");
    memory
}

/// The game's movie folder under `root`.
pub fn folder(root: &Path) -> PathBuf {
    let folder = root.join("game/installed/Empire Earth/Data/Movies");
    assert!(folder.ends_with("Movies"), "the install's folder");
    folder
}

/// Whether `events` hold a press that ends a movie: Escape, Space, or a mouse button.
pub fn skip_pressed(events: &[platform::Event]) -> bool {
    use platform::Event;
    let skips = events.iter().any(|event| match event {
        Event::KeyDown(key) => matches!(platform::scan_code(*key), Some(0x01 | 0x39)),
        Event::MouseDown { .. } => true,
        _ => false,
    });
    assert!(!skips || !events.is_empty(), "a press among the events");
    skips
}

/// Whether `events` hold a key that stops a movie the interface plays (`EEUIManager::
/// UpdateKeyboard` 0065c99d, which polls DirectInput keys 1, 0x1c and 0x39 each frame and posts
/// the stop message): Escape, Return or Space. Unlike the intro's own wait, Return stops it too.
pub fn stop_key_pressed(events: &[platform::Event]) -> bool {
    let stops = events.iter().any(|event| match event {
        platform::Event::KeyDown(key) => {
            matches!(platform::scan_code(*key), Some(0x01 | 0x1c | 0x39))
        }
        _ => false,
    });
    assert!(!stops || !events.is_empty(), "a press among the events");
    stops
}

/// One movie playing.
pub struct Playing {
    bytes: Vec<u8>,
    decoder: Option<bink::video::Decoder<'static>>,
    /// Frames decoded, and the movie's frame count and rate.
    decoded: u32,
    frames: u32,
    rate: (u32, u32),
    size: (u32, u32),
    /// The last decoded picture as pixels, the movie's size.
    picture: Vec<u32>,
    /// The picture stretched to the frame, for a GPU's snapshot.
    stretched: Vec<u32>,
    /// The sound, interleaved stereo at the speaker's rate, how much is queued, and the output.
    samples: Vec<i16>,
    pushed: usize,
    audio: Option<platform::Audio>,
    started: Option<Instant>,
}

impl std::fmt::Debug for Playing {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        assert!(self.decoded <= self.frames, "never past the last frame");
        assert!(self.pushed <= self.samples.len());
        f.debug_struct("Playing")
            .field("decoded", &self.decoded)
            .field("frames", &self.frames)
            .finish_non_exhaustive()
    }
}

impl Drop for Playing {
    fn drop(&mut self) {
        let Some(decoder) = self.decoder.take() else { return };
        if let Ok(mut pool) = POOL.lock() {
            pool.push(decoder.into_memory());
        }
    }
}

impl Playing {
    /// Opens the movie at `path`, its sound decoded whole; `heard` opens an audio output.
    pub fn open(path: &Path, heard: bool) -> Result<Playing, String> {
        let small = std::fs::metadata(path).is_ok_and(|m| m.len() <= FILE_BYTES_MAX);
        let bytes =
            std::fs::read(path).ok().filter(|_| small).ok_or(format!("{}", path.display()))?;
        let movie = bink::Movie::parse(&bytes).map_err(|e| format!("{}: {e:?}", path.display()))?;
        let (frames, size) = (movie.frames, (movie.width, movie.height));
        let rate = (movie.rate_numerator, movie.rate_denominator);
        let samples = sound_of(&movie).unwrap_or_default();
        let decoder = bink::video::Decoder::new(size.0, size.1, movie.revision, memory())
            .map_err(|e| format!("{}: {e:?}", path.display()))?;
        let audio = if heard { platform::Audio::open(crate::speaker::RATE).ok() } else { None };
        let pixels = (size.0 * size.1) as usize;
        let playing = Playing {
            bytes,
            decoder: Some(decoder),
            decoded: 0,
            frames,
            rate,
            size,
            picture: vec![0; pixels],
            stretched: Vec::new(),
            samples,
            pushed: 0,
            audio,
            started: None,
        };
        assert!(playing.frames > 0 && playing.rate.1 > 0, "the container checked both");
        assert_eq!(playing.picture.len(), pixels, "a pixel for each of the movie's");
        Ok(playing)
    }

    /// The frame due `elapsed` after the first was shown.
    fn due(&self, elapsed: Duration) -> u64 {
        let (numerator, denominator) = (u128::from(self.rate.0), u128::from(self.rate.1));
        let due = elapsed.as_nanos() * numerator / (denominator * 1_000_000_000);
        assert!(denominator > 0, "a rate");
        u64::try_from(due).unwrap_or(u64::MAX)
    }

    /// Decodes up to the frame due at `elapsed` and feeds the sound. False once the last frame
    /// has had its time (or a frame failed to decode): the movie is over.
    pub fn advance_to(&mut self, elapsed: Duration) -> bool {
        let due = self.due(elapsed);
        if due >= u64::from(self.frames) {
            return false;
        }
        let target = u32::try_from(due).unwrap_or(u32::MAX).min(self.decoded + CATCH_UP_MAX);
        let Ok(movie) = bink::Movie::parse(&self.bytes) else { return false };
        let Some(decoder) = self.decoder.as_mut() else { return false };
        while self.decoded <= target {
            let decoded =
                movie.frame(self.decoded).ok().is_some_and(|f| decoder.decode(f.video).is_ok());
            if !decoded {
                return false;
            }
            self.decoded += 1;
        }
        bink::color::to_rgb(&decoder.planes(), &mut self.picture);
        self.feed();
        assert!(self.decoded <= self.frames, "never past the last frame");
        true
    }

    /// Plays on by the wall clock, from the first call.
    pub fn advance(&mut self) -> bool {
        let started = *self.started.get_or_insert_with(Instant::now);
        let going = self.advance_to(started.elapsed());
        assert!(self.started.is_some(), "the clock started");
        going
    }

    /// Queues the sound a quarter of a second ahead.
    fn feed(&mut self) {
        let Some(audio) = self.audio.as_mut() else { return };
        let wanted = AHEAD.saturating_sub(audio.queued()) & !1;
        let end = (self.pushed + wanted).min(self.samples.len());
        let pushed = audio.push(&self.samples[self.pushed..end]);
        self.pushed += pushed;
        assert!(self.pushed <= self.samples.len(), "never past the sound's end");
        assert_eq!(pushed % 2, 0, "whole stereo frames");
    }

    /// Draws the picture over the whole frame: into the pixels, or with a GPU as a snapshot
    /// the size of the frame.
    pub fn draw(&mut self, canvas: &mut view::interface::Canvas<'_>, frame: (u32, u32)) {
        let (width, height) = frame;
        assert!(width > 0 && height > 0, "a frame with pixels");
        let count = (width * height) as usize;
        if let Some(quads) = canvas.quads.as_deref_mut() {
            self.stretched.resize(count, 0);
            stretch(&self.picture, self.size, &mut self.stretched, frame, 0xff00_0000);
            let version =
                u64::from(self.decoded) << 32 | u64::from(width) << 16 | u64::from(height);
            let snapshot = view::interface::Snapshot { id: SNAPSHOT_ID, version };
            let picture = view::interface::Picture { width, height, texels: &self.stretched };
            let mode = view::interface::Mode::Replace;
            let primitive = view::interface::Primitive::Image {
                snapshot,
                at: (0, 0),
                picture: Some((picture, mode)),
            };
            quads.record(primitive);
            return;
        }
        assert_eq!(canvas.pixels.len(), count, "a whole frame");
        stretch(&self.picture, self.size, canvas.pixels, frame, 0);
    }
}

/// Stretches `picture` (`from`, its size) over `pixels` (`to`), nearest texel, each pixel
/// or-ed with `alpha`.
fn stretch(picture: &[u32], from: (u32, u32), pixels: &mut [u32], to: (u32, u32), alpha: u32) {
    assert_eq!(picture.len() as u64, u64::from(from.0) * u64::from(from.1), "the picture");
    assert_eq!(pixels.len() as u64, u64::from(to.0) * u64::from(to.1), "the frame");
    let index = |value: u64| usize::try_from(value).expect("an index into a picture in memory");
    for y in 0..u64::from(to.1) {
        let row = index(y * u64::from(from.1) / u64::from(to.1) * u64::from(from.0));
        let line = &mut pixels[index(y * u64::from(to.0))..][..index(u64::from(to.0))];
        for (x, pixel) in (0u64..).zip(line.iter_mut()) {
            let column = index(x * u64::from(from.0) / u64::from(to.0));
            *pixel = picture[row + column] | alpha;
        }
    }
}

/// The movie's first track, decoded whole, as interleaved stereo at the speaker's rate.
fn sound_of(movie: &bink::Movie) -> Option<Vec<i16>> {
    let track = movie.tracks().next()?;
    let mut decoder = bink::audio::Decoder::new(track).ok()?;
    let mut samples = Vec::new();
    let mut buffer = vec![0i16; 1 << 18];
    for number in 0..movie.frames {
        let Some(packet) = movie.frame(number).ok()?.audio[0] else { continue };
        let count = decoder.decode(packet, &mut buffer).ok()?;
        samples.extend_from_slice(&buffer[..count as usize]);
    }
    let stereo: Vec<i16> = if decoder.channels() == 1 {
        samples.iter().flat_map(|s| [*s, *s]).collect()
    } else {
        samples
    };
    assert_eq!(stereo.len() % 2, 0, "whole stereo frames");
    Some(crate::mp3_voice::resample(&stereo, track.rate, crate::speaker::RATE))
}

/// The intro: the movies of [`INTRO`] that the install has, played in turn.
#[derive(Debug)]
pub struct Intro {
    left: Vec<PathBuf>,
    playing: Option<Playing>,
    heard: bool,
}

impl Intro {
    /// The intro from the install under `root`; `heard` plays its sound.
    pub fn new(root: &Path, heard: bool) -> Intro {
        let folder = folder(root);
        let mut left: Vec<PathBuf> =
            INTRO.iter().filter_map(|name| crate::voices::find(&folder, name)).collect();
        left.reverse();
        assert!(left.len() <= INTRO.len(), "the three at most");
        Intro { left, playing: None, heard }
    }

    /// One frame of the intro: the movie playing (the next one opened when one ends or is
    /// skipped) drawn over the frame. False once every movie has played.
    pub fn frame(
        &mut self,
        events: &[platform::Event],
        canvas: &mut view::interface::Canvas<'_>,
        frame: (u32, u32),
    ) -> bool {
        if skip_pressed(events) {
            self.playing = None;
        }
        for _ in 0..=INTRO.len() {
            if let Some(playing) = self.playing.as_mut() {
                if playing.advance() {
                    playing.draw(canvas, frame);
                    return true;
                }
                self.playing = None;
            }
            let Some(next) = self.left.pop() else { return false };
            self.playing =
                Playing::open(&next, self.heard).map_err(|e| eprintln!("a movie: {e}")).ok();
        }
        assert!(self.playing.is_none() && self.left.is_empty(), "every movie tried");
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The intro opens the install's three movies in the original's order; Sierra.bik plays
    /// its first frames by its own clock (30 a second: frame 15 at half a second), and runs
    /// out after its 270th frame's time. Skipped without the install.
    #[test]
    fn the_intro_plays_by_the_movies_clock() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let intro = Intro::new(&root, false);
        if intro.left.len() != INTRO.len() {
            return;
        }
        assert!(intro.left.last().is_some_and(|p| p.ends_with("Sierra.bik")), "Sierra first");
        let mut playing = Playing::open(&folder(&root).join("Sierra.bik"), false).expect("opens");
        assert!(playing.advance_to(Duration::from_millis(500)));
        assert_eq!(playing.decoded, 9, "eight frames a call at most: 0 to 8");
        assert!(playing.advance_to(Duration::from_millis(500)));
        assert_eq!(playing.decoded, 16, "frame 15 due at half a second");
        assert_eq!(playing.samples.len(), 794_880, "the sound, decoded whole");
        assert!(!playing.advance_to(Duration::from_secs(9)), "over after 270 frames");
    }

    /// Each press skips the movie playing and the next one starts at once, drawn into the
    /// frame; after the third the intro is over and the menus take the frame.
    #[test]
    fn each_press_skips_one_movie() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let mut intro = Intro::new(&root, false);
        if intro.left.len() != INTRO.len() {
            return;
        }
        let mut pixels = vec![0x00ab_cdefu32; 64 * 48];
        let escape = [platform::Event::KeyDown(platform::KEY_ESCAPE)];
        let mut canvas = view::interface::Canvas::new(&mut pixels);
        assert!(intro.frame(&[], &mut canvas, (64, 48)), "Sierra.bik plays");
        assert_eq!(intro.left.len(), 2);
        assert!(intro.frame(&escape, &mut canvas, (64, 48)), "skipped to SSSI.bik");
        assert_eq!(intro.left.len(), 1);
        assert!(intro.frame(&escape, &mut canvas, (64, 48)), "skipped to the intro");
        assert!(intro.left.is_empty());
        assert!(!intro.frame(&escape, &mut canvas, (64, 48)), "the menus next");
        assert!(intro.playing.is_none());
        assert!(pixels.iter().all(|p| *p != 0x00ab_cdef), "every pixel drawn by a movie");
    }

    /// A stretched picture keeps its corners and doubles evenly.
    #[test]
    fn a_picture_stretches_to_the_frame() {
        let picture = [1, 2, 3, 4];
        let mut pixels = [0u32; 16];
        stretch(&picture, (2, 2), &mut pixels, (4, 4), 0xff00_0000);
        assert_eq!(pixels[0], 0xff00_0001);
        assert_eq!(pixels[3], 0xff00_0002);
        assert_eq!(pixels[15], 0xff00_0004);
        assert_eq!(pixels[5], 0xff00_0001, "the top left quarter is the first texel");
    }

    /// Escape and Space skip, a mouse press skips, other keys do not.
    #[test]
    fn the_original_keys_skip() {
        use platform::{Button, Event};
        assert!(skip_pressed(&[Event::KeyDown(platform::KEY_ESCAPE)]));
        assert!(skip_pressed(&[Event::MouseDown { button: Button::Left, x: 1, y: 1 }]));
        assert!(!skip_pressed(&[Event::KeyDown(platform::KEY_RETURN)]));
        assert!(stop_key_pressed(&[Event::KeyDown(platform::KEY_RETURN)]), "the interface's stop");
        assert!(stop_key_pressed(&[Event::KeyDown(platform::KEY_ESCAPE)]));
        assert!(!stop_key_pressed(&[Event::MouseDown { button: Button::Left, x: 1, y: 1 }]));
        assert!(!skip_pressed(&[]));
    }
}
