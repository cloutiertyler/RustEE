//! Sound output on Linux through ALSA's `default` device (`libasound`, which PipeWire and
//! PulseAudio serve too): signed 16-bit stereo, written by a thread of its own that takes the
//! samples the game has pushed, and silence where there are none.
//!
//! Run on Ubuntu 24.04 (arm64) through the `snd-aloop` loopback card and ALSA's `null` device
//! (`notes/platform.md` 7.9); never yet on a machine with a speaker.

use crate::Error;
use crate::linux::{functions, library};
use std::collections::VecDeque;
use std::ffi::{c_char, c_void};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError, mpsc};
use std::time::{Duration, Instant};

functions!(Alsa {
    open = c"snd_pcm_open": (*mut *mut c_void, *const c_char, i32, i32) -> i32;
    set = c"snd_pcm_set_params": (*mut c_void, i32, i32, u32, u32, i32, u32) -> i32;
    write = c"snd_pcm_writei": (*mut c_void, *const i16, u64) -> i64;
    recover = c"snd_pcm_recover": (*mut c_void, i32, i32) -> i32;
    close = c"snd_pcm_close": (*mut c_void) -> i32;
});

/// `SND_PCM_FORMAT_S16_LE` and `SND_PCM_ACCESS_RW_INTERLEAVED`.
const S16_LE: i32 = 2;
const INTERLEAVED: i32 = 3;
/// The device's own buffer, in microseconds.
const LATENCY: u32 = 80_000;
/// Frames written at a time, about 12 ms at 44,100 Hz, and their samples.
const CHUNK_FRAMES: u32 = 512;
const CHUNK_SAMPLES: usize = 2 * CHUNK_FRAMES as usize;
/// Samples the game may queue ahead at most: a second of stereo at 48 kHz.
const QUEUED_MAX: usize = 2 * 48_000;
const _: () = assert!(QUEUED_MAX % 2 == 0 && CHUNK_SAMPLES % 2 == 0, "whole stereo frames");

type Shared = Arc<Mutex<VecDeque<i16>>>;

/// An open output, played by its own thread.
pub struct Audio {
    shared: Shared,
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Audio {
    pub fn open(rate: u32) -> Result<Audio, Error> {
        if rate == 0 || rate > 192_000 {
            return Err(Error::BadFrame);
        }
        let (shared, stop) = (Shared::default(), Arc::new(AtomicBool::new(false)));
        let (queue, flag) = (Arc::clone(&shared), Arc::clone(&stop));
        let (opened, answer) = mpsc::channel();
        let thread = std::thread::Builder::new()
            .name("audio".to_owned())
            .spawn(move || play(rate, &queue, &flag, &opened))
            .map_err(|_| Error::System)?;
        if answer.recv() != Ok(true) {
            let _ = thread.join();
            return Err(Error::System);
        }
        assert!(!stop.load(Ordering::Relaxed), "running");
        assert!(!thread.is_finished(), "and waiting for samples");
        Ok(Audio { shared, stop, thread: Some(thread) })
    }

    pub fn push(&mut self, samples: &[i16]) -> usize {
        let mut waiting = self.shared.lock().unwrap_or_else(PoisonError::into_inner);
        let taken = samples.len().min(QUEUED_MAX.saturating_sub(waiting.len())) & !1;
        waiting.extend(&samples[..taken]);
        assert!(waiting.len() <= QUEUED_MAX, "a bounded queue");
        assert_eq!(taken % 2, 0, "whole frames");
        taken
    }

    pub fn queued(&self) -> usize {
        let queued = self.shared.lock().unwrap_or_else(PoisonError::into_inner).len();
        assert!(queued <= QUEUED_MAX, "a bounded queue");
        assert_eq!(queued % 2, 0, "whole frames wait");
        queued
    }
}

impl Drop for Audio {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
        assert!(self.thread.is_none(), "the device's thread has finished");
        assert!(self.stop.load(Ordering::Relaxed), "as it was told");
    }
}

/// The next chunk of `shared`, silence where there is none.
fn chunk(shared: &Shared) -> [i16; CHUNK_SAMPLES] {
    let mut waiting = shared.lock().unwrap_or_else(PoisonError::into_inner);
    let before = waiting.len();
    let taken = std::array::from_fn(|_| waiting.pop_front().unwrap_or(0));
    assert_eq!(before % 2, 0, "whole frames wait");
    assert_eq!(before - waiting.len(), before.min(CHUNK_SAMPLES), "all there is for it");
    taken
}

/// The default device opened at `rate`, with the library's functions.
fn device(rate: u32) -> Result<(Alsa, *mut c_void), Error> {
    assert!(rate > 0, "a rate");
    let alsa = Alsa::load(library(c"libasound.so.2")?)?;
    let mut pcm: *mut c_void = std::ptr::null_mut();
    // SAFETY: the name is NUL-terminated, and the open device is written into a local; a device
    // that refuses the format is closed once.
    unsafe {
        if (alsa.open)(&raw mut pcm, c"default".as_ptr(), 0, 0) < 0 || pcm.is_null() {
            return Err(Error::System);
        }
        if (alsa.set)(pcm, S16_LE, INTERLEAVED, 2, rate, 1, LATENCY) < 0 {
            (alsa.close)(pcm);
            return Err(Error::System);
        }
    }
    assert!(!pcm.is_null(), "an open device");
    Ok((alsa, pcm))
}

/// Whether the writes since the device last made one wait have run so far ahead of any buffer
/// it could have (twice the latency asked for) that it is not playing them at their rate: ALSA's
/// `null` device, and others with no clock of their own, take every write at once.
fn unpaced(frames_since_wait: u64, rate: u32) -> bool {
    assert!(rate > 0, "a rate");
    let buffer_frames = u64::from(rate) * u64::from(LATENCY) / 1_000_000;
    assert!(buffer_frames < u64::from(rate), "a buffer under a second");
    frames_since_wait > 2 * buffer_frames + u64::from(CHUNK_FRAMES)
}

/// The device's thread: opens it, saying whether it could, then writes chunk after chunk, each
/// write waiting for room, until told to stop. A device that is gone, or that takes writes
/// without waiting (`unpaced`), takes the samples at their rate all the same, by the clock, so
/// the game goes on without sound and the thread does not spin.
fn play(rate: u32, shared: &Shared, stop: &AtomicBool, opened: &mpsc::Sender<bool>) {
    assert!(rate > 0, "a rate");
    let Ok((alsa, pcm)) = device(rate) else {
        let _ = opened.send(false);
        return;
    };
    let _ = opened.send(true);
    let pause = Duration::from_secs(1) * CHUNK_FRAMES / rate;
    let mut frames_since_wait = 0u64;
    // While the clock paces the writes: when it began, and the frames written since.
    let mut by_clock: Option<(Instant, u64)> = None;
    while !stop.load(Ordering::Relaxed) {
        let samples = chunk(shared);
        let start = Instant::now();
        // SAFETY: the device is open, and `samples` holds the frames named.
        let written = unsafe { (alsa.write)(pcm, samples.as_ptr(), u64::from(CHUNK_FRAMES)) };
        let waited = start.elapsed() > pause / 4;
        frames_since_wait = if waited { 0 } else { frames_since_wait + u64::from(CHUNK_FRAMES) };
        let error = i32::try_from(written.min(0)).unwrap_or(-1);
        // SAFETY: the device is open; an underrun is recovered from, silently.
        let lost = error < 0 && unsafe { (alsa.recover)(pcm, error, 1) } < 0;
        if !lost && !unpaced(frames_since_wait, rate) {
            by_clock = None;
            continue;
        }
        let (since, frames) = by_clock.get_or_insert((start, 0));
        *frames += u64::from(CHUNK_FRAMES);
        let due = *since + Duration::from_secs(*frames) / rate;
        std::thread::sleep(due.saturating_duration_since(Instant::now()));
    }
    // SAFETY: the device was opened above and is closed once.
    unsafe { (alsa.close)(pcm) };
    assert!(stop.load(Ordering::Relaxed), "stopped when asked");
}

#[cfg(test)]
mod tests {
    use super::{CHUNK_FRAMES, CHUNK_SAMPLES, Shared, chunk, unpaced};

    /// A device is paced while what it took without a wait fits twice its buffer (80 ms, 3,528
    /// frames at 44,100 Hz) and a chunk; past that the clock paces it.
    #[test]
    fn writes_that_never_wait_are_paced_by_the_clock() {
        let limit = 2 * 3_528 + u64::from(CHUNK_FRAMES);
        assert!(!unpaced(0, 44_100));
        assert!(!unpaced(limit, 44_100));
        assert!(unpaced(limit + 1, 44_100));
        assert!(unpaced(u64::MAX / 2, 8_000));
    }

    /// Samples are taken in order, silence after them.
    #[test]
    fn chunks_end_in_silence() {
        let shared = Shared::default();
        shared.lock().unwrap().extend([1i16, 2, 3, 4]);
        let taken = chunk(&shared);
        assert_eq!(taken[..5], [1, 2, 3, 4, 0]);
        assert_eq!(taken.len(), CHUNK_SAMPLES);
        assert!(shared.lock().unwrap().is_empty());
    }

    /// With no ALSA on the machine, opening says so and leaves no thread.
    #[test]
    fn no_library_is_an_error() {
        if crate::linux::library(c"libasound.so.2").is_err() {
            assert!(super::Audio::open(44_100).is_err());
        }
        assert!(super::Audio::open(0).is_err(), "no rate");
    }
}
