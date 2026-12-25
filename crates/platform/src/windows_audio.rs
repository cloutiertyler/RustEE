//! Sound output on Windows through the waveform audio interface (`winmm`'s `waveOut`): signed
//! 16-bit stereo, four buffers cycling. A thread of its own owns the device: it waits on an
//! event the device signals as each buffer finishes, refills the finished ones from the samples
//! the game has pushed (silence where there are none), and writes them back. Only the queue of
//! samples and a stop flag cross between threads; the device's handles never leave its thread.
//!
//! The device may go (a headset unplugged, a Bluetooth one switched off) or not be there yet.
//! `WAVE_MAPPER` follows a change of the system's default by itself; when the device fails or
//! stops finishing buffers the thread closes it and tries the default again every second, and
//! meanwhile takes the samples at the rate they would have played, into nothing, so the game's
//! sounds and a movie go on in time and are heard again once there is a device.

use std::collections::VecDeque;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

type Handle = *mut c_void;

/// `WAVEFORMATEX`.
#[repr(C)]
struct Format {
    tag: u16,
    channels: u16,
    samples_per_second: u32,
    bytes_per_second: u32,
    block_align: u16,
    bits_per_sample: u16,
    extra_size: u16,
}

/// `WAVEHDR`.
#[repr(C)]
struct Header {
    data: *mut u8,
    length: u32,
    recorded: u32,
    user: usize,
    flags: u32,
    loops: u32,
    next: *mut Header,
    reserved: usize,
}

#[link(name = "winmm")]
unsafe extern "system" {
    fn waveOutOpen(
        device: *mut Handle,
        id: u32,
        format: *const Format,
        callback: usize,
        instance: usize,
        flags: u32,
    ) -> u32;
    fn waveOutPrepareHeader(device: Handle, header: *mut Header, size: u32) -> u32;
    fn waveOutUnprepareHeader(device: Handle, header: *mut Header, size: u32) -> u32;
    fn waveOutWrite(device: Handle, header: *mut Header, size: u32) -> u32;
    fn waveOutReset(device: Handle) -> u32;
    fn waveOutClose(device: Handle) -> u32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateEventW(
        attributes: *const c_void,
        manual: i32,
        initial: i32,
        name: *const u16,
    ) -> Handle;
    fn WaitForSingleObject(handle: Handle, milliseconds: u32) -> u32;
    fn CloseHandle(handle: Handle) -> i32;
}

/// `WAVE_MAPPER`: the system's default output.
const WAVE_MAPPER: u32 = u32::MAX;
/// `CALLBACK_EVENT`: the device signals an event as each buffer finishes.
const CALLBACK_EVENT: u32 = 0x0005_0000;
const WAVE_FORMAT_PCM: u16 = 1;
/// `WHDR_DONE`: the device has finished with a buffer.
const WHDR_DONE: u32 = 1;
/// Buffers in flight, and frames in each (about 23 ms at 44,100 Hz).
const BUFFERS: usize = 4;
const BUFFER_FRAMES: u32 = 1024;
const BUFFER_SAMPLES: usize = 2 * BUFFER_FRAMES as usize;
/// Samples the game may queue ahead at most: a second of stereo at 48 kHz.
const QUEUED_MAX: usize = 2 * 48_000;
/// How long the thread waits for a finished buffer before looking at the stop flag again.
const WAIT_MILLISECONDS: u32 = 20;
/// How long without a device before the default is tried again, and how long a device may take
/// to finish a buffer (one is 23 ms) before it is taken to be gone.
const TRY_AGAIN: Duration = Duration::from_secs(1);
const STALLED: Duration = Duration::from_secs(2);
const _: () = assert!(QUEUED_MAX % 2 == 0, "whole stereo frames");
const _: () = assert!(BUFFER_SAMPLES % 2 == 0, "whole stereo frames");
const _: () = assert!(size_of::<Header>() == 48, "WAVEHDR on 64 bits");

/// The samples waiting to play, shared with the device's thread.
type Shared = Arc<Mutex<VecDeque<i16>>>;

/// An open output, played by its own thread.
pub struct Audio {
    shared: Shared,
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Audio {
    pub fn open(rate: u32) -> Result<Audio, crate::Error> {
        if rate == 0 || rate > 192_000 {
            return Err(crate::Error::BadFrame);
        }
        let shared: Shared = Arc::new(Mutex::new(VecDeque::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let (queue, flag) = (Arc::clone(&shared), Arc::clone(&stop));
        let (opened, answer) = mpsc::channel();
        let thread = std::thread::Builder::new()
            .name("audio".to_owned())
            .spawn(move || play(rate, (&queue, &flag), opened))
            .map_err(|_| crate::Error::System)?;
        // A device may take most of a second to open. What is pushed plays from then on, so
        // that a movie's sound starts with its picture; no device is no reason to fail.
        let _ = answer.recv();
        assert!(rate > 0, "an open output has a rate");
        assert!(!stop.load(Ordering::Relaxed), "running");
        Ok(Audio { shared, stop, thread: Some(thread) })
    }

    /// Queues interleaved stereo samples to play; returns how many were accepted (the queue
    /// holds at most about a second).
    pub fn push(&mut self, samples: &[i16]) -> usize {
        let mut waiting = self.shared.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let room = QUEUED_MAX.saturating_sub(waiting.len()) & !1;
        let taken = samples.len().min(room) & !1;
        waiting.extend(&samples[..taken]);
        assert!(waiting.len() <= QUEUED_MAX, "a bounded queue");
        assert_eq!(taken % 2, 0, "whole frames");
        taken
    }

    /// Samples waiting to play.
    pub fn queued(&self) -> usize {
        let queued = self.shared.lock().unwrap_or_else(std::sync::PoisonError::into_inner).len();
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
        assert!(self.stop.load(Ordering::Relaxed), "the thread was told to stop");
        assert!(self.thread.is_none(), "the device's thread has finished");
    }
}

/// The device, its event and its buffers, owned by the device's thread.
struct Device {
    device: Handle,
    event: Handle,
    headers: Box<[Header; BUFFERS]>,
    buffers: Box<[[i16; BUFFER_SAMPLES]; BUFFERS]>,
    /// When a buffer was last finished.
    finished: Instant,
}

/// No device: the samples are taken at their rate and heard by nobody.
struct Sink {
    since: Instant,
    /// Stereo frames taken since then.
    taken: u64,
}

impl Sink {
    fn start() -> Sink {
        let sink = Sink { since: Instant::now(), taken: 0 };
        assert_eq!(sink.taken, 0, "nothing taken yet");
        sink
    }

    /// Takes from `shared` what would have played by `elapsed` since the start at `rate`
    /// frames a second and was not taken yet; what had not come by then is not waited for.
    fn take(&mut self, elapsed: Duration, rate: u32, shared: &Shared) {
        let due = elapsed.as_micros().saturating_mul(u128::from(rate)) / 1_000_000;
        let due = u64::try_from(due).unwrap_or(u64::MAX).max(self.taken);
        let samples = usize::try_from((due - self.taken).saturating_mul(2)).unwrap_or(usize::MAX);
        let mut waiting = shared.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let count = samples.min(waiting.len());
        waiting.drain(..count);
        self.taken = due;
        assert_eq!(waiting.len() % 2, 0, "whole frames");
        assert!(count <= samples, "no more than was due");
    }
}

/// The device's thread: keeps every finished buffer refilled and written until told to stop,
/// then closes the device. Without a device, or once it has failed, a [`Sink`] takes its place
/// until one opens. Tells `opened` once the first try is over.
fn play(rate: u32, (shared, stop): (&Shared, &AtomicBool), opened: mpsc::Sender<()>) {
    assert!(rate > 0, "a rate");
    let mut device = Device::start(rate, shared);
    let _ = opened.send(());
    drop(opened);
    let (mut sink, mut tried) = (Sink::start(), Instant::now());
    while !stop.load(Ordering::Relaxed) {
        if let Some(playing) = device.as_mut() {
            if playing.turn(shared) {
                continue;
            }
            device.take().into_iter().for_each(Device::close);
            (sink, tried) = (Sink::start(), Instant::now());
        }
        sink.take(sink.since.elapsed(), rate, shared);
        if tried.elapsed() >= TRY_AGAIN {
            device = Device::start(rate, shared);
            tried = Instant::now();
        }
        std::thread::sleep(Duration::from_millis(u64::from(WAIT_MILLISECONDS)));
    }
    device.into_iter().for_each(Device::close);
    assert!(stop.load(Ordering::Relaxed), "stopped when asked");
}

impl Device {
    /// The default output opened, its buffers filled and playing; none when there is none, or it
    /// takes no buffer.
    fn start(rate: u32, shared: &Shared) -> Option<Device> {
        assert!(rate > 0, "a rate");
        let mut device = Device::open(rate)?;
        for index in 0..BUFFERS {
            if !device.refill(index, shared) {
                device.close();
                return None;
            }
        }
        assert!(!device.device.is_null(), "an open device");
        Some(device)
    }

    /// Waits for a finished buffer, a moment at most, and refills every finished one. False
    /// once the device has failed or finishes nothing any more.
    fn turn(&mut self, shared: &Shared) -> bool {
        assert!(!self.event.is_null(), "the device's event");
        // SAFETY: the event is live until the device closes.
        unsafe { WaitForSingleObject(self.event, WAIT_MILLISECONDS) };
        for index in 0..BUFFERS {
            // SAFETY: the device writes `flags` from its own thread; it is read volatile.
            let flags = unsafe { std::ptr::read_volatile(&raw const self.headers[index].flags) };
            if flags & WHDR_DONE == 0 {
                continue;
            }
            if !self.refill(index, shared) {
                return false;
            }
            self.finished = Instant::now();
        }
        assert!(!self.device.is_null(), "an open device");
        self.finished.elapsed() < STALLED
    }

    /// Opens the default output at `rate` frames a second, with its event and prepared buffers.
    fn open(rate: u32) -> Option<Device> {
        let format = Format {
            tag: WAVE_FORMAT_PCM,
            channels: 2,
            samples_per_second: rate,
            bytes_per_second: rate * 4,
            block_align: 4,
            bits_per_sample: 16,
            extra_size: 0,
        };
        assert_eq!(format.block_align, format.channels * format.bits_per_sample / 8);
        // SAFETY: an unnamed auto-reset event, unsignalled, with default security.
        let event = unsafe { CreateEventW(std::ptr::null(), 0, 0, std::ptr::null()) };
        if event.is_null() {
            return None;
        }
        let mut device: Handle = std::ptr::null_mut();
        // SAFETY: `format` is a valid PCM description that outlives the call; the event is
        // live; `device` receives the open device.
        let status = unsafe {
            waveOutOpen(
                &raw mut device,
                WAVE_MAPPER,
                &raw const format,
                event as usize,
                0,
                CALLBACK_EVENT,
            )
        };
        if status != 0 || device.is_null() {
            // SAFETY: the event was made above and is closed once.
            unsafe { CloseHandle(event) };
            return None;
        }
        let mut made = Device {
            device,
            event,
            headers: Box::new(std::array::from_fn(|_| header())),
            buffers: Box::new([[0; BUFFER_SAMPLES]; BUFFERS]),
            finished: Instant::now(),
        };
        for index in 0..BUFFERS {
            made.headers[index].data = made.buffers[index].as_mut_ptr().cast();
            // SAFETY: the header points at its buffer, both boxed and alive until `close`.
            unsafe { waveOutPrepareHeader(device, &raw mut made.headers[index], HEADER_SIZE) };
        }
        assert!(!made.device.is_null(), "an open device");
        Some(made)
    }

    /// Fills buffer `index` from the shared samples, silence where there are none, and writes
    /// it to the device. Whether the device took it.
    fn refill(&mut self, index: usize, shared: &Shared) -> bool {
        assert!(index < BUFFERS, "one of the buffers");
        let mut waiting = shared.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        for slot in &mut self.buffers[index] {
            *slot = waiting.pop_front().unwrap_or(0);
        }
        assert!(waiting.len() <= QUEUED_MAX, "a bounded queue");
        drop(waiting);
        // SAFETY: the header is prepared and the device has finished with it (or never had
        // it); writing hands it over until it is marked done again.
        unsafe { waveOutWrite(self.device, &raw mut self.headers[index], HEADER_SIZE) == 0 }
    }

    /// Stops the device, takes its buffers back and closes it and its event.
    fn close(mut self) {
        assert!(!self.device.is_null(), "a live device");
        // SAFETY: the device is live; resetting marks every buffer done, so each can be
        // unprepared; then the device and the event are closed once.
        let given_back = unsafe {
            waveOutReset(self.device);
            let mut given_back = true;
            for header in self.headers.iter_mut() {
                given_back &= waveOutUnprepareHeader(self.device, header, HEADER_SIZE) == 0;
            }
            given_back &= waveOutClose(self.device) == 0;
            CloseHandle(self.event);
            given_back
        };
        assert!(self.headers.len() == BUFFERS, "every buffer");
        if !given_back {
            // A device that failed may still name its buffers: they are left to it.
            Box::leak(self.headers);
            Box::leak(self.buffers);
        }
    }
}

/// `WAVEHDR`'s size, as the calls take it.
#[allow(clippy::cast_possible_truncation, reason = "48 bytes, asserted above")]
const HEADER_SIZE: u32 = size_of::<Header>() as u32;

/// An empty header of one buffer's length, its data pointed later.
fn header() -> Header {
    let length = u32::try_from(BUFFER_SAMPLES * 2).expect("a small buffer");
    assert!(length > 0, "room for samples");
    assert_eq!(length % 2, 0, "whole 16-bit samples");
    Header {
        data: std::ptr::null_mut(),
        length,
        recorded: 0,
        user: 0,
        flags: 0,
        loops: 0,
        next: std::ptr::null_mut(),
        reserved: 0,
    }
}

#[cfg(test)]
mod tests {
    use super::{Shared, Sink};
    use std::time::Duration;

    /// With no device the samples go at their rate: 10 ms at 44,100 Hz is 441 frames, each
    /// call takes what came due since the last, and an empty queue is not made up for later.
    #[test]
    fn without_a_device_the_samples_still_go_at_their_rate() {
        let shared = Shared::default();
        let queued = || shared.lock().unwrap().len();
        shared.lock().unwrap().extend(vec![1i16; 2 * 1000]);
        let mut sink = Sink::start();
        sink.take(Duration::from_millis(10), 44_100, &shared);
        assert_eq!(queued(), 2 * (1000 - 441));
        sink.take(Duration::from_millis(10), 44_100, &shared);
        assert_eq!(queued(), 2 * (1000 - 441), "nothing more is due");
        sink.take(Duration::from_millis(5), 44_100, &shared);
        assert_eq!(queued(), 2 * (1000 - 441), "nor by a clock read out of turn");
        sink.take(Duration::from_secs(1), 44_100, &shared);
        assert_eq!(queued(), 0, "all of it, and no more than there was");
        shared.lock().unwrap().extend(vec![1i16; 2 * 1000]);
        sink.take(Duration::from_millis(1010), 44_100, &shared);
        assert_eq!(queued(), 2 * (1000 - 441), "the gap is not made up for");
    }
}
