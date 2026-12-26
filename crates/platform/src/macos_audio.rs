//! Sound output on macOS through Core Audio's AudioQueue (AudioToolbox): signed 16-bit stereo,
//! three buffers cycling. The queue's own thread calls back for each buffer as it empties; the
//! callback refills it from the samples the game has pushed, silence where there are none, and
//! hands it back.
//!
//! The queue names no device, so the system moves it to the new default output as headphones
//! come and go. Should it stop all the same (`output_watch`), it is opened again on a thread of
//! its own, since Core Audio can take its time while devices change, and the samples waiting
//! play on. A queue whose device goes away takes no buffer again (a USB or Bluetooth output
//! unplugged; `tests::an_output_whose_device_goes_away_moves_to_the_default` takes a real one
//! away), so Core Audio's word that the device died, or that the default output changed, has the
//! watch look again after a fifth of a second rather than a second.
//! Several outputs of the process may play on one device (`LISTENED`).
//!
//! An output that does not open, the first time or again, is tried again in the same way: Core
//! Audio may refuse a device it is still setting up, and there may be none yet. Until one opens
//! the samples go at the rate they would have played, unheard (`Unheard`), as on Windows, so the
//! game's sounds and a movie go on in time.

use crate::output_watch::Watch;
use std::collections::VecDeque;
use std::ffi::c_void;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, Once};
use std::thread::JoinHandle;

/// `AudioStreamBasicDescription`.
#[repr(C)]
struct Format {
    sample_rate: f64,
    format_id: u32,
    format_flags: u32,
    bytes_per_packet: u32,
    frames_per_packet: u32,
    bytes_per_frame: u32,
    channels_per_frame: u32,
    bits_per_channel: u32,
    reserved: u32,
}

/// `AudioQueueBuffer`.
#[repr(C)]
struct QueueBuffer {
    capacity: u32,
    data: *mut c_void,
    size: u32,
    user_data: *mut c_void,
    packet_description_capacity: u32,
    packet_descriptions: *mut c_void,
    packet_description_count: u32,
}

type Queue = *mut c_void;
type Callback = extern "C" fn(*mut c_void, Queue, *mut QueueBuffer);

#[link(name = "AudioToolbox", kind = "framework")]
unsafe extern "C" {
    fn AudioQueueNewOutput(
        format: *const Format,
        callback: Callback,
        user_data: *mut c_void,
        run_loop: *mut c_void,
        run_loop_mode: *const c_void,
        flags: u32,
        queue: *mut Queue,
    ) -> i32;
    fn AudioQueueAllocateBuffer(queue: Queue, bytes: u32, buffer: *mut *mut QueueBuffer) -> i32;
    fn AudioQueueEnqueueBuffer(
        queue: Queue,
        buffer: *mut QueueBuffer,
        packets: u32,
        descriptions: *const c_void,
    ) -> i32;
    fn AudioQueueStart(queue: Queue, start_time: *const c_void) -> i32;
    fn AudioQueueDispose(queue: Queue, immediate: u8) -> i32;
    fn AudioQueueSetProperty(queue: Queue, id: u32, data: *const c_void, size: u32) -> i32;
    #[cfg(test)]
    fn AudioQueuePause(queue: Queue) -> i32;
}

/// `AudioObjectPropertyAddress`.
#[repr(C)]
struct Address {
    selector: u32,
    scope: u32,
    element: u32,
}

type Listener = extern "C" fn(u32, u32, *const Address, *mut c_void) -> i32;

#[link(name = "CoreAudio", kind = "framework")]
unsafe extern "C" {
    fn AudioObjectGetPropertyData(
        object: u32,
        address: *const Address,
        qualifier_size: u32,
        qualifier: *const c_void,
        size: *mut u32,
        data: *mut c_void,
    ) -> i32;
    fn AudioObjectAddPropertyListener(
        object: u32,
        address: *const Address,
        listener: Listener,
        client_data: *mut c_void,
    ) -> i32;
    fn AudioObjectRemovePropertyListener(
        object: u32,
        address: *const Address,
        listener: Listener,
        client_data: *mut c_void,
    ) -> i32;
}

/// `kAudioObjectSystemObject`, and the properties listened to: the default output
/// (`kAudioHardwarePropertyDefaultOutputDevice`) and whether a device is still there
/// (`kAudioDevicePropertyDeviceIsAlive`), in the global scope of the main element.
const SYSTEM_OBJECT: u32 = 1;
const DEFAULT_OUTPUT: u32 = u32::from_be_bytes(*b"dOut");
const DEVICE_IS_ALIVE: u32 = u32::from_be_bytes(*b"livn");
const SCOPE_GLOBAL: u32 = u32::from_be_bytes(*b"glob");
/// `kAudioQueueProperty_CurrentDevice`: the unique id of the device a queue plays on.
const QUEUE_CURRENT_DEVICE: u32 = u32::from_be_bytes(*b"aqcd");

/// How many times Core Audio has said that the default output changed, and that a device an
/// output of this process plays on went away. Statics, so that a word arriving late, from a
/// listener as it is removed, still has somewhere to go.
static DEFAULT_CHANGES: AtomicU64 = AtomicU64::new(0);
static DEVICES_GONE: AtomicU64 = AtomicU64::new(0);

/// The listener for both words, called on Core Audio's own thread with the counter it was added
/// with (`counter`). After a word about the default output the next push looks at the output
/// soon, in case the system did not move it. A device played on changes whether it is alive
/// only as it goes, and then the next push opens the output again at once: a buffer or two the
/// queue takes after its device went would otherwise count as playing.
extern "C" fn heard(
    _object: u32,
    count: u32,
    _addresses: *const Address,
    client: *mut c_void,
) -> i32 {
    assert!(!client.is_null(), "added with its counter");
    // SAFETY: the client data is one of the two static counters, `counter` gives them.
    let counter = unsafe { &*client.cast_const().cast::<AtomicU64>() };
    assert!(count >= 1, "a word names the property it is about");
    counter.fetch_add(u64::from(count), Ordering::Relaxed);
    0
}

/// The client data that has `heard` count in `counter`.
fn counter(counter: &'static AtomicU64) -> *mut c_void {
    let client = std::ptr::from_ref(counter).cast_mut().cast::<c_void>();
    assert!(!client.is_null(), "a reference is never null");
    assert!(
        std::ptr::eq(counter, &DEFAULT_CHANGES) || std::ptr::eq(counter, &DEVICES_GONE),
        "one of the two"
    );
    client
}

/// `property` of an object as a whole: the global scope, the main element.
const fn global(property: u32) -> Address {
    assert!(property != 0, "a property code is four characters, never nothing");
    Address { selector: property, scope: SCOPE_GLOBAL, element: 0 }
}

/// The system's default output device, or none when it has none or will not say.
fn default_output() -> Option<u32> {
    let address = global(DEFAULT_OUTPUT);
    let (mut device, mut size) = (0u32, 4u32);
    // SAFETY: the system object has the property, whose value is an `AudioObjectID`, and
    // `device` has the room `size` says.
    let status = unsafe {
        AudioObjectGetPropertyData(
            SYSTEM_OBJECT,
            &address,
            0,
            std::ptr::null(),
            &mut size,
            (&raw mut device).cast(),
        )
    };
    assert!(size <= 4, "one device id");
    assert!(status != 0 || size == 4, "a whole id when it answers");
    assert!(status != 0 || device != SYSTEM_OBJECT, "a device, not the system");
    (status == 0 && device != 0).then_some(device)
}

/// Listens, once for the process, for the default output to change. Without the word, the
/// watch's second is the backstop.
fn listen_for_default_output() {
    static LISTENING: Once = Once::new();
    LISTENING.call_once(|| {
        let address = global(DEFAULT_OUTPUT);
        assert_eq!(address.selector, DEFAULT_OUTPUT, "the system's property");
        // SAFETY: a listener with the signature Core Audio calls and no client data; it is
        // never removed, since the process listens for as long as it lives.
        let status = unsafe {
            AudioObjectAddPropertyListener(
                SYSTEM_OBJECT,
                &address,
                heard,
                counter(&DEFAULT_CHANGES),
            )
        };
        if status != 0 {
            eprintln!("Core Audio will not say when the default output changes ({status})");
        }
    });
    assert!(LISTENING.is_completed(), "asked once, whatever the answer");
}

/// `kAudioHardwareIllegalOperationError`, which Core Audio answers to a listener it already has:
/// the same function and client data on the same device.
const ALREADY_LISTENING: i32 = i32::from_be_bytes(*b"nope");

/// The device each output of the process listens to, one entry an output. Core Audio keeps one
/// listener a device for all of them, and several outputs are open at once while a movie plays
/// over the menus' or the game's sound; so the listener goes with the last of them and not
/// with the first, which would leave the others without the word.
static LISTENED: Mutex<Vec<u32>> = Mutex::new(Vec::new());

/// Listens for `device` to go away, on behalf of one output; whether Core Audio will say.
/// `heard` takes no lock, so holding this one through the call blocks nothing.
fn listen_to(device: u32) -> bool {
    assert!(device != 0 && device != SYSTEM_OBJECT, "a device, not the system");
    let mut listened = LISTENED.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let address = global(DEVICE_IS_ALIVE);
    // SAFETY: a listener with the signature Core Audio calls, and a static counter for its client
    // data; called after it is removed, it would only count.
    let status =
        unsafe { AudioObjectAddPropertyListener(device, &address, heard, counter(&DEVICES_GONE)) };
    // Asked even when the list has the device: a new one may have the number of one that went.
    let listening = status == 0 || status == ALREADY_LISTENING;
    if listening {
        listened.push(device);
    }
    assert!(!listening || listened.contains(&device), "counted");
    listening
}

/// One output that listened to `device` closes: the last one takes the listener with it.
fn listen_no_more(device: u32) {
    let mut listened = LISTENED.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let at = listened.iter().position(|d| *d == device).expect("counted by `listen_to`");
    let others = listened.iter().filter(|d| **d == device).count() - 1;
    listened.swap_remove(at);
    assert_eq!(listened.iter().filter(|d| **d == device).count(), others, "one output fewer");
    if others == 0 {
        let address = global(DEVICE_IS_ALIVE);
        // SAFETY: the listener `listen_to` added, with the same address and client data; a device
        // already gone answers with an error, which changes nothing.
        unsafe {
            AudioObjectRemovePropertyListener(device, &address, heard, counter(&DEVICES_GONE))
        };
    }
    assert!(device != SYSTEM_OBJECT, "a device, not the system");
}

/// A device for an output to name rather than follow the default (a test's, which it takes
/// away): its object id, and its unique id (a `CFStringRef`, alive while the output opens).
#[derive(Debug, Clone, Copy)]
struct Device {
    id: u32,
    unique_id: *const c_void,
}

/// `kAudioFormatLinearPCM` ('lpcm'), signed and packed.
const LINEAR_PCM: u32 = u32::from_be_bytes(*b"lpcm");
const SIGNED_PACKED: u32 = 4 | 8;
/// Buffers in flight, and frames in each (about 23 ms at 44,100 Hz).
const BUFFERS: usize = 3;
const BUFFER_FRAMES: u32 = 1024;
/// Samples the game may queue ahead at most: a second of stereo at 48 kHz.
const QUEUED_MAX: usize = 2 * 48_000;
/// Frames over which the last sample falls to silence when the samples run out, so that running
/// dry makes no click: 3 ms.
const FADE_FRAMES: u16 = 128;
const _: () = assert!(QUEUED_MAX % 2 == 0, "whole stereo frames");
const _: () = assert!((FADE_FRAMES as u32) < BUFFER_FRAMES, "within a buffer");
const _: () = assert!(BUFFER_FRAMES * 4 <= 1 << 20, "a small buffer");

/// What the game and the queue's thread share: the samples waiting to play, and how it goes.
#[derive(Debug, Default)]
struct Waiting {
    samples: VecDeque<i16>,
    /// The last frame played, which a fade starts from.
    last: [i16; 2],
    /// Whether samples were playing as of the last buffer: running out then is an underrun.
    playing: bool,
    /// Buffers taken, and how many of them the samples ran out in.
    taken: u64,
    underruns: u64,
    /// While no output is open, how the samples go without one.
    unheard: Option<Unheard>,
}

/// No output: when that began (nanoseconds of the output's clock), and the stereo frames that
/// have gone since.
#[derive(Debug, Clone, Copy)]
struct Unheard {
    since: u64,
    gone: u64,
}

impl Waiting {
    /// Without an output, lets go of the samples that would have played by `now` at `rate` frames
    /// a second; what had not come by then is not waited for.
    fn pass(&mut self, now: u64, rate: u32) {
        assert!(rate > 0, "a rate");
        let Some(unheard) = self.unheard.as_mut() else { return };
        let elapsed = u128::from(now.saturating_sub(unheard.since));
        let due = u64::try_from(elapsed * u128::from(rate) / 1_000_000_000).unwrap_or(u64::MAX);
        let due = due.max(unheard.gone);
        let samples = usize::try_from((due - unheard.gone).saturating_mul(2));
        unheard.gone = due;
        let count = samples.unwrap_or(usize::MAX).min(self.samples.len()) & !1;
        self.samples.drain(..count);
        assert_eq!(self.samples.len() % 2, 0, "whole stereo frames");
    }

    /// Fills `out` (whole stereo frames) with the samples waiting, then a short fade and silence
    /// where there are none.
    fn fill(&mut self, out: &mut [i16]) {
        assert_eq!(out.len() % 2, 0, "whole stereo frames");
        let given = out.len().min(self.samples.len()) & !1;
        for (slot, sample) in out.iter_mut().zip(self.samples.drain(..given)) {
            *slot = sample;
        }
        if given >= 2 {
            self.last = [out[given - 2], out[given - 1]];
        }
        let from = std::mem::take(&mut self.last);
        for (frame, pair) in out[given..].chunks_exact_mut(2).enumerate() {
            let left = i32::from(FADE_FRAMES) - i32::try_from(frame).unwrap_or(i32::MAX - 1) - 1;
            for (slot, start) in pair.iter_mut().zip(from) {
                let faded = i32::from(start) * left.max(0) / i32::from(FADE_FRAMES);
                *slot = i16::try_from(faded).unwrap_or(0);
            }
        }
        let short = given < out.len();
        if !short {
            self.last = from;
        }
        self.underruns += u64::from(short && (self.playing || given > 0));
        self.playing = !short;
        self.taken += 1;
        assert!(self.underruns <= self.taken, "one a buffer at most");
        assert!(self.samples.len() <= QUEUED_MAX, "a bounded queue");
    }
}

type Shared = Mutex<Waiting>;

fn locked(shared: &Shared) -> MutexGuard<'_, Waiting> {
    shared.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Why an output did not open: the call that failed, and Core Audio's answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Refused {
    call: &'static str,
    status: i32,
}

/// An AudioQueue playing from the shared samples.
struct Output {
    queue: Queue,
    /// The pointer the callback receives: one strong reference, released on drop.
    user_data: *const Shared,
    /// The device whose going away is listened to, if one was found.
    listened: Option<u32>,
}

// SAFETY: an AudioQueue may be used from any thread, and `user_data` is a strong reference to
// an `Arc` of a `Mutex`, itself shared between threads.
unsafe impl Send for Output {}

impl Output {
    /// Opens the system's output at `rate` and starts it: the default output, or `named`.
    fn open(rate: u32, shared: &Arc<Shared>, named: Option<Device>) -> Result<Output, Refused> {
        listen_for_default_output();
        let format = Format {
            sample_rate: f64::from(rate),
            format_id: LINEAR_PCM,
            format_flags: SIGNED_PACKED,
            bytes_per_packet: 4,
            frames_per_packet: 1,
            bytes_per_frame: 4,
            channels_per_frame: 2,
            bits_per_channel: 16,
            reserved: 0,
        };
        assert_eq!(format.bytes_per_frame, format.channels_per_frame * format.bits_per_channel / 8);
        assert!(format.sample_rate > 0.0, "a rate");
        let user_data = Arc::into_raw(Arc::clone(shared));
        let mut queue: Queue = std::ptr::null_mut();
        // SAFETY: `format` is a valid description that outlives the call; `refill` has the
        // callback's signature; `user_data` is a live `Arc` pointer kept until `drop`; null run
        // loop and mode ask for the queue's own thread; `queue` receives the new queue.
        let status = unsafe {
            AudioQueueNewOutput(
                &format,
                refill,
                user_data.cast_mut().cast(),
                std::ptr::null_mut(),
                std::ptr::null(),
                0,
                &mut queue,
            )
        };
        if status != 0 || queue.is_null() {
            // SAFETY: the queue was not made, so nothing else holds this reference.
            unsafe { drop(Arc::from_raw(user_data)) };
            return Err(Refused { call: "AudioQueueNewOutput", status });
        }
        let mut output = Output { queue, user_data, listened: None };
        if let Some(device) = named {
            assert!(!device.unique_id.is_null(), "a device's unique id");
            assert!(device.id != SYSTEM_OBJECT, "a device, not the system");
            let size = u32::try_from(size_of::<*const c_void>()).unwrap_or(8);
            // SAFETY: the queue is live and not started; the property's value is a
            // `CFStringRef`, read (and retained) by the queue during the call.
            let status = unsafe {
                AudioQueueSetProperty(
                    output.queue,
                    QUEUE_CURRENT_DEVICE,
                    (&raw const device.unique_id).cast(),
                    size,
                )
            };
            if status != 0 {
                return Err(Refused { call: "AudioQueueSetProperty", status });
            }
        }
        let device = named.map(|device| device.id).or_else(default_output);
        output.listened = device.filter(|device| listen_to(*device));
        for _ in 0..BUFFERS {
            let mut buffer: *mut QueueBuffer = std::ptr::null_mut();
            // SAFETY: `queue` is the live queue made above; `buffer` receives the allocation.
            let status =
                unsafe { AudioQueueAllocateBuffer(output.queue, BUFFER_FRAMES * 4, &mut buffer) };
            if status != 0 || buffer.is_null() {
                return Err(Refused { call: "AudioQueueAllocateBuffer", status });
            }
            // Prime it by running the callback once: silence as the program starts, the samples
            // waiting when the output is opened again.
            refill(output.user_data.cast_mut().cast(), output.queue, buffer);
        }
        let primed = locked(shared).taken;
        assert!(primed >= BUFFERS as u64, "every buffer is filled before the queue starts");
        // SAFETY: the queue is live and primed; null asks to start as soon as possible.
        let status = unsafe { AudioQueueStart(output.queue, std::ptr::null()) };
        if status != 0 {
            return Err(Refused { call: "AudioQueueStart", status });
        }
        assert!(!output.queue.is_null(), "a live queue");
        Ok(output)
    }
}

impl Drop for Output {
    fn drop(&mut self) {
        assert!(!self.queue.is_null(), "a live queue");
        assert!(!self.user_data.is_null(), "its reference, not yet released");
        if let Some(device) = self.listened {
            listen_no_more(device);
        }
        // SAFETY: the queue is live; disposing immediately stops its thread, so the callback
        // will not run again and the user data's reference can be released.
        unsafe {
            AudioQueueDispose(self.queue, 1);
            drop(Arc::from_raw(self.user_data));
        }
    }
}

/// Core Audio's words so far: the default output changed, a device played on went away.
fn words() -> (u64, u64) {
    let words = (DEFAULT_CHANGES.load(Ordering::Relaxed), DEVICES_GONE.load(Ordering::Relaxed));
    assert!(words.0 < u64::MAX && words.1 < u64::MAX, "counts that do not wrap");
    words
}

/// An open output.
pub struct Audio {
    rate: u32,
    shared: Arc<Shared>,
    /// The output playing; none while it is opened again, or when it did not open.
    output: Option<Output>,
    opening: Option<JoinHandle<Result<Output, Refused>>>,
    /// Why it did not open the last time that failed.
    refused: Option<Refused>,
    watch: Watch,
    clock: crate::Clock,
    /// Core Audio's words about devices (`DEFAULT_CHANGES`, `DEVICES_GONE`) as last seen.
    words_seen: (u64, u64),
}

impl Audio {
    /// Opens the default output at `rate`. One that does not open yet is no reason to fail: it is
    /// tried again as samples are pushed.
    pub fn open(rate: u32) -> Result<Audio, crate::Error> {
        let audio = Audio::open_on(rate, None)?;
        assert!(audio.output.is_some() != audio.refused.is_some(), "playing, or why not");
        Ok(audio)
    }

    /// Opens the output at `rate` on `named`, or on the default output; tried again, it is the
    /// default one.
    fn open_on(rate: u32, named: Option<Device>) -> Result<Audio, crate::Error> {
        if rate == 0 {
            return Err(crate::Error::BadFrame);
        }
        let clock = crate::Clock::start()?;
        let shared = Arc::new(Shared::default());
        let words_seen = words();
        let opened = Output::open(rate, &shared, named);
        let now = clock.nanoseconds();
        let watch = Watch::new(now);
        let (output, opening, refused) = (None, None, None);
        let mut audio = Audio { rate, shared, output, opening, refused, watch, clock, words_seen };
        audio.settle(opened, now);
        if audio.output.is_none() {
            // A device still being set up is ready in a moment.
            audio.watch.hasten(now);
        }
        let holders = 1 + usize::from(audio.output.is_some());
        assert!(Arc::strong_count(&audio.shared) == holders, "shared with the queue alone");
        Ok(audio)
    }

    /// Takes what came of opening the output at `now`: it plays, or the samples go unheard until
    /// it is tried again. A new reason is told once.
    fn settle(&mut self, opened: Result<Output, Refused>, now: u64) {
        assert!(self.output.is_none(), "one output at a time");
        match opened {
            Ok(output) => {
                self.output = Some(output);
                locked(&self.shared).unheard = None;
            }
            Err(refused) => {
                if self.refused != Some(refused) {
                    let Refused { call, status } = refused;
                    eprintln!("no sound output opened ({call}: {status}); it is tried again");
                }
                self.refused = Some(refused);
                locked(&self.shared).unheard.get_or_insert(Unheard { since: now, gone: 0 });
            }
        }
        assert!(self.output.is_some() || self.refused.is_some(), "playing, or why not");
    }

    /// Queues interleaved stereo samples to play; returns how many were accepted (the queue
    /// holds at most about a second).
    pub fn push(&mut self, samples: &[i16]) -> usize {
        self.keep_open();
        let mut waiting = locked(&self.shared);
        let room = QUEUED_MAX.saturating_sub(waiting.samples.len()) & !1;
        let taken = samples.len().min(room) & !1;
        waiting.samples.extend(&samples[..taken]);
        assert!(waiting.samples.len() <= QUEUED_MAX, "a bounded queue");
        assert_eq!(taken % 2, 0, "whole frames");
        taken
    }

    /// Opens the output again when it has stopped taking samples, without waiting for it.
    fn keep_open(&mut self) {
        assert!(self.opening.is_none() || self.output.is_none(), "one output at a time");
        if let Some(thread) = self.opening.take_if(|thread| thread.is_finished()) {
            let panicked = Refused { call: "its thread", status: 0 };
            let opened = thread.join().unwrap_or(Err(panicked));
            self.settle(opened, self.clock.nanoseconds());
        }
        locked(&self.shared).pass(self.clock.nanoseconds(), self.rate);
        if self.opening.is_some() {
            return;
        }
        let (seen, now) =
            (std::mem::replace(&mut self.words_seen, words()), self.clock.nanoseconds());
        if self.words_seen.0 != seen.0 {
            self.watch.hasten(now);
        }
        let gone = self.words_seen.1 != seen.1;
        if gone {
            // Again soon, should this opening fail too.
            self.watch.hasten(now);
        }
        let taken = locked(&self.shared).taken;
        if !gone && !self.watch.stopped(taken, now) {
            return;
        }
        let (rate, shared, stopped) = (self.rate, Arc::clone(&self.shared), self.output.take());
        let open = move || {
            drop(stopped);
            Output::open(rate, &shared, None)
        };
        self.opening = std::thread::Builder::new().name("audio output".to_owned()).spawn(open).ok();
        assert!(self.output.is_none(), "the stopped output is given up");
    }

    /// Samples waiting to play.
    pub fn queued(&self) -> usize {
        let mut waiting = locked(&self.shared);
        waiting.pass(self.clock.nanoseconds(), self.rate);
        let queued = waiting.samples.len();
        assert!(queued <= QUEUED_MAX, "a bounded queue");
        assert!(queued % 2 == 0, "whole stereo frames");
        queued
    }

    /// How many times the samples ran out while they played.
    pub fn underruns(&self) -> u64 {
        let waiting = locked(&self.shared);
        assert!(waiting.underruns <= waiting.taken, "one a buffer at most");
        waiting.underruns
    }
}

/// The queue's callback: fills `buffer` from the shared samples and enqueues it again.
extern "C" fn refill(user_data: *mut c_void, queue: Queue, buffer: *mut QueueBuffer) {
    // SAFETY: `user_data` is the `Arc` pointer `open` made, alive until `drop` disposes the
    // queue; borrowing it does not change its count.
    let shared = unsafe { &*user_data.cast::<Shared>() };
    // SAFETY: the queue hands us a buffer it allocated, which nothing else touches until we
    // enqueue it.
    let buffer_ref = unsafe { &mut *buffer };
    let samples = (buffer_ref.capacity / 2) as usize;
    // SAFETY: `data` points at `capacity` bytes, room for `samples` 16-bit samples.
    let out = unsafe { std::slice::from_raw_parts_mut(buffer_ref.data.cast::<i16>(), samples) };
    locked(shared).fill(out);
    assert_eq!(samples % 2, 0, "whole stereo frames");
    buffer_ref.size = buffer_ref.capacity;
    assert_eq!(buffer_ref.size, buffer_ref.capacity, "a full buffer");
    // SAFETY: the buffer belongs to this queue and is filled; no packet descriptions for PCM.
    unsafe { AudioQueueEnqueueBuffer(queue, buffer, 0, std::ptr::null()) };
}

#[cfg(test)]
mod tests {
    use super::{Audio, AudioQueuePause, DEVICES_GONE, Device, FADE_FRAMES, Unheard, Waiting};
    use std::ffi::c_void;
    use std::sync::atomic::Ordering;
    use std::sync::{Mutex, MutexGuard, PoisonError};

    /// The tests that take an output or a device away take turns: Core Audio's words are counted
    /// for the whole process, so one test's word would have another's output opened again.
    fn turn() -> MutexGuard<'static, ()> {
        static TURN: Mutex<()> = Mutex::new(());
        TURN.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Samples play in order; where they run out the last frame falls to silence within the
    /// fade, and that counts as one underrun however long the silence lasts. Silence before
    /// anything has played is none.
    #[test]
    fn running_dry_fades_and_is_counted_once() {
        let mut waiting = Waiting::default();
        let mut out = vec![7i16; 1024];
        waiting.fill(&mut out);
        assert!(out.iter().all(|s| *s == 0) && waiting.underruns == 0, "nothing yet");
        waiting.samples.extend((0..1024).map(|i| if i % 2 == 0 { 8000 } else { -8000 }));
        waiting.samples.extend([8000, -8000, 12_800, -6400]);
        waiting.fill(&mut out);
        assert!(out.chunks(2).all(|f| f == [8000, -8000]) && waiting.underruns == 0);
        waiting.fill(&mut out);
        assert_eq!(out[..4], [8000, -8000, 12_800, -6400]);
        assert_eq!(out[4..6], [12_700, -6350], "the first step of the fade");
        let left: Vec<i16> = out[4..].chunks(2).map(|f| f[0]).collect();
        assert!(left.windows(2).all(|w| w[1] <= w[0]), "falling");
        assert!(left[usize::from(FADE_FRAMES) - 1..].iter().all(|s| *s == 0), "then silent");
        assert_eq!(waiting.underruns, 1);
        waiting.fill(&mut out);
        assert!(out.iter().all(|s| *s == 0), "still silent");
        assert_eq!((waiting.underruns, waiting.taken), (1, 4), "once");
    }

    /// With no output the samples go at their rate: 10 ms at 44,100 Hz is 441 frames, each call
    /// takes what came due since the last, and an empty queue is not made up for later. With one
    /// they are left to it.
    #[test]
    fn without_an_output_the_samples_still_go_at_their_rate() {
        const MILLISECOND: u64 = 1_000_000;
        let mut waiting = Waiting::default();
        waiting.samples.extend([1i16; 2 * 1000]);
        waiting.pass(10 * MILLISECOND, 44_100);
        assert_eq!(waiting.samples.len(), 2 * 1000, "the output's to take");
        waiting.unheard = Some(Unheard { since: 5 * MILLISECOND, gone: 0 });
        for now in [15, 15, 7] {
            waiting.pass(now * MILLISECOND, 44_100);
            assert_eq!(waiting.samples.len(), 2 * (1000 - 441), "10 ms, once");
        }
        waiting.pass(1005 * MILLISECOND, 44_100);
        assert_eq!(waiting.samples.len(), 0, "all of it, and no more than there was");
        waiting.samples.extend([1i16; 2 * 1000]);
        waiting.pass(1015 * MILLISECOND, 44_100);
        assert_eq!(waiting.samples.len(), 2 * (1000 - 441), "the gap is not made up for");
    }

    /// An output refused when it is first opened (here for naming a device that does not exist, as
    /// Core Audio may refuse one it is still setting up) is no failure: its samples go unheard,
    /// and it is soon opened again, on the default device, and plays.
    #[test]
    fn an_output_refused_at_first_is_tried_again() {
        let _turn = turn();
        let Some(default) = super::default_output() else {
            eprintln!("no sound output here; skipping");
            return;
        };
        let unique_id = string("empire-earth.test.no-such-device");
        let named = Device { id: default, unique_id };
        let mut audio = Audio::open_on(44_100, Some(named)).expect("no failure");
        // SAFETY: made above; a queue would have retained its own reference.
        unsafe { CFRelease(unique_id) };
        assert!(audio.output.is_none(), "no such device");
        eprintln!("refused: {:?}", audio.refused);
        let second = vec![0i16; 2 * 44_100];
        assert_eq!(audio.push(&second), second.len(), "taken all the same");
        std::thread::sleep(std::time::Duration::from_millis(50));
        assert!(audio.queued() < second.len(), "and gone in time");
        let clock = crate::Clock::start().expect("a clock");
        while audio.output.is_none() && clock.nanoseconds() < 10_000_000_000 {
            std::thread::sleep(std::time::Duration::from_millis(10));
            audio.push(&[]);
        }
        assert!(audio.output.is_some(), "never opened: {:?}", audio.refused);
        eprintln!("it opened {} ms later", clock.nanoseconds() / 1_000_000);
        let taken = super::locked(&audio.shared).taken;
        std::thread::sleep(std::time::Duration::from_millis(200));
        let playing = super::locked(&audio.shared).taken - taken;
        assert!(playing >= 4, "and plays: {playing} buffers in 200 ms");
    }

    /// An output that stops taking samples (paused here by hand, as a device that went away
    /// leaves it) is opened again within a few seconds, and the samples waiting play on.
    #[test]
    fn a_stopped_output_is_opened_again() {
        let _turn = turn();
        let mut audio = Audio::open(44_100).expect("a rate");
        if audio.output.is_none() {
            eprintln!("no sound output here ({:?}); skipping", audio.refused);
            return;
        }
        let second = vec![0i16; 2 * 44_100];
        audio.push(&second);
        let queue = audio.output.as_ref().expect("open").queue;
        // SAFETY: the queue is live.
        assert_eq!(unsafe { AudioQueuePause(queue) }, 0, "it stops");
        std::thread::sleep(std::time::Duration::from_millis(100));
        let stuck = audio.queued();
        for _ in 0..100 {
            std::thread::sleep(std::time::Duration::from_millis(50));
            audio.push(&[]);
            if audio.queued() < stuck && audio.output.is_some() {
                break;
            }
        }
        assert!(audio.output.is_some(), "open again");
        assert!(audio.queued() < stuck, "and playing: {} of {stuck}", audio.queued());
    }

    #[link(name = "CoreAudio", kind = "framework")]
    unsafe extern "C" {
        fn AudioHardwareCreateAggregateDevice(description: *const c_void, device: *mut u32) -> i32;
        fn AudioHardwareDestroyAggregateDevice(device: u32) -> i32;
    }

    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        static kCFTypeDictionaryKeyCallBacks: u8;
        static kCFTypeDictionaryValueCallBacks: u8;
        static kCFTypeArrayCallBacks: u8;
        fn CFDictionaryCreate(
            allocator: *const c_void,
            keys: *const *const c_void,
            values: *const *const c_void,
            count: isize,
            key_callbacks: *const c_void,
            value_callbacks: *const c_void,
        ) -> *const c_void;
        fn CFArrayCreate(
            allocator: *const c_void,
            values: *const *const c_void,
            count: isize,
            callbacks: *const c_void,
        ) -> *const c_void;
        fn CFNumberCreate(
            allocator: *const c_void,
            kind: isize,
            value: *const c_void,
        ) -> *const c_void;
        fn CFStringCreateWithBytes(
            allocator: *const c_void,
            bytes: *const u8,
            length: isize,
            encoding: u32,
            external: u8,
        ) -> *const c_void;
        fn CFRelease(object: *const c_void);
    }

    /// A Core Foundation string of `text` (UTF-8, `kCFStringEncodingUTF8`), to release.
    fn string(text: &str) -> *const c_void {
        let length = isize::try_from(text.len()).expect("short");
        // SAFETY: `text`'s bytes are valid for its length, and copied.
        let made = unsafe {
            CFStringCreateWithBytes(std::ptr::null(), text.as_ptr(), length, 0x0800_0100, 0)
        };
        assert!(!made.is_null(), "a string");
        made
    }

    /// A Core Foundation dictionary of `pairs`, which it retains; to release.
    fn dictionary(pairs: &[(&str, *const c_void)]) -> *const c_void {
        let keys: Vec<*const c_void> = pairs.iter().map(|(key, _)| string(key)).collect();
        let values: Vec<*const c_void> = pairs.iter().map(|(_, value)| *value).collect();
        let count = isize::try_from(pairs.len()).expect("few");
        // SAFETY: as many keys as values, all live objects, retained by the dictionary with the
        // standard callbacks; the keys made here are released after.
        let made = unsafe {
            let made = CFDictionaryCreate(
                std::ptr::null(),
                keys.as_ptr(),
                values.as_ptr(),
                count,
                (&raw const kCFTypeDictionaryKeyCallBacks).cast(),
                (&raw const kCFTypeDictionaryValueCallBacks).cast(),
            );
            keys.iter().for_each(|key| CFRelease(*key));
            made
        };
        assert!(!made.is_null(), "a dictionary");
        made
    }

    /// A device made for the test and taken away during it: an aggregate device of one
    /// sub-device (the default output), private to this process so no other program and no
    /// setting sees it (`AudioHardwareCreateAggregateDevice`, `kAudioAggregateDeviceIsPrivateKey`).
    /// Its unique id names the process, so two test runs at once do not meet.
    fn private_device(under: u32) -> Option<(u32, *const c_void)> {
        let mut uid: *const c_void = std::ptr::null();
        let address = super::global(u32::from_be_bytes(*b"uid "));
        let mut size = u32::try_from(size_of::<*const c_void>()).expect("small");
        // SAFETY: a device's `kAudioDevicePropertyDeviceUID` is a `CFStringRef`, to release.
        let status = unsafe {
            super::AudioObjectGetPropertyData(
                under,
                &address,
                0,
                std::ptr::null(),
                &mut size,
                (&raw mut uid).cast(),
            )
        };
        if status != 0 || uid.is_null() {
            return None;
        }
        let one = 1i32;
        let unique_id = string(&format!("empire-earth.test.{}", std::process::id()));
        // SAFETY: `one` outlives the call; `kCFNumberSInt32Type` is 3.
        let private = unsafe { CFNumberCreate(std::ptr::null(), 3, (&raw const one).cast()) };
        let sub_device = dictionary(&[("uid", uid)]);
        // SAFETY: one live dictionary, retained by the array.
        let sub_devices = unsafe {
            CFArrayCreate(
                std::ptr::null(),
                &sub_device,
                1,
                (&raw const kCFTypeArrayCallBacks).cast(),
            )
        };
        let name = string("Empire Earth test output");
        let description = dictionary(&[
            ("uid", unique_id),
            ("name", name),
            ("private", private),
            ("subdevices", sub_devices),
            ("master", uid),
        ]);
        let mut device = 0u32;
        // SAFETY: a description of the keys `AudioHardware.h` gives an aggregate device.
        let status = unsafe { AudioHardwareCreateAggregateDevice(description, &mut device) };
        // SAFETY: each was made above and is retained where it is still needed.
        unsafe {
            for made in [private, sub_device, sub_devices, name, description, uid] {
                CFRelease(made);
            }
        }
        (status == 0 && device != 0).then_some((device, unique_id))
    }

    /// An output on `named`, a device just made. Core Audio may refuse it at first (GitHub's Mac
    /// did once, 2026-12-26, for the second device of the same unique id), so this tries for five
    /// seconds; a failure says what was refused, how often, and whether the device was alive.
    fn opened_on(named: Device) -> Audio {
        let clock = crate::Clock::start().expect("a clock");
        let mut refusals = 0;
        loop {
            let audio = Audio::open_on(44_100, Some(named)).expect("a rate");
            if audio.output.is_some() {
                if refusals > 0 {
                    let waited = clock.nanoseconds() / 1_000_000;
                    eprintln!("the new device opened after {refusals} refusals, {waited} ms");
                }
                return audio;
            }
            refusals += 1;
            assert!(
                clock.nanoseconds() < 5_000_000_000,
                "refused {refusals} times: {:?}, alive: {:?}",
                audio.refused,
                alive(named.id)
            );
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }

    /// `kAudioDevicePropertyDeviceIsAlive` of `device`, or Core Audio's error.
    fn alive(device: u32) -> Result<bool, i32> {
        let address = super::global(super::DEVICE_IS_ALIVE);
        let (mut alive, mut size) = (0u32, 4u32);
        // SAFETY: the property is a `UInt32`, and `alive` has the room `size` says.
        let status = unsafe {
            super::AudioObjectGetPropertyData(
                device,
                &address,
                0,
                std::ptr::null(),
                &mut size,
                (&raw mut alive).cast(),
            )
        };
        if status == 0 { Ok(alive != 0) } else { Err(status) }
    }

    /// A real output device taken away while it plays, as a USB or Bluetooth output is
    /// unplugged: its queue takes no buffer again (seen on a mini, 2026-12-21), Core Audio says the
    /// device died, and the output is opened again on the default one at once (201 ms on a mini,
    /// most of it the opening), well before the watch's second, and plays the samples that waited.
    #[test]
    fn an_output_whose_device_goes_away_moves_to_the_default() {
        let _turn = turn();
        moves_to_the_default(false);
    }

    /// The same for an output that shared its device with another of the process, opened first and
    /// closed before the device goes: a movie's sound and the game's. Core Audio has one listener
    /// for both, which must stay for the one still open.
    #[test]
    fn an_output_still_hears_of_its_device_after_another_closed() {
        let _turn = turn();
        moves_to_the_default(true);
    }

    /// Takes a private device away from an output playing on it, one that `shared` it at first with
    /// an output opened before it, and checks that it plays on, on the default device, in time.
    fn moves_to_the_default(shared: bool) {
        let Some(default) = super::default_output() else {
            eprintln!("no sound output here; skipping");
            return;
        };
        let Some((device, unique_id)) = private_device(default) else {
            eprintln!("no aggregate device could be made here; skipping");
            return;
        };
        let named = Device { id: device, unique_id };
        let listened = |audio: &Audio| audio.output.as_ref().and_then(|o| o.listened);
        let other = shared.then(|| opened_on(named));
        let mut audio = opened_on(named);
        assert_eq!(listened(&audio), Some(device), "listened to");
        assert!(other.as_ref().is_none_or(|o| listened(o) == Some(device)), "and by the other");
        drop(other);
        audio.push(&vec![0i16; 2 * 44_100]);
        let clock = crate::Clock::start().expect("a clock");
        while super::locked(&audio.shared).taken < 10 && clock.nanoseconds() < 2_000_000_000 {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let changes = DEVICES_GONE.load(Ordering::Relaxed);
        // SAFETY: the device made above, which the output names.
        let status = unsafe { AudioHardwareDestroyAggregateDevice(device) };
        // SAFETY: made by `private_device`; the queue retained its own reference.
        unsafe { CFRelease(unique_id) };
        assert_eq!(status, 0, "taken away");
        let gone = clock.nanoseconds();
        let mut moved = None;
        while clock.nanoseconds() - gone < 3_000_000_000 {
            std::thread::sleep(std::time::Duration::from_millis(10));
            audio.push(&[]);
            if listened(&audio) == Some(default) {
                moved = Some(clock.nanoseconds() - gone);
                break;
            }
        }
        let state = (listened(&audio), audio.output.is_some(), super::words());
        let moved = moved.unwrap_or_else(|| panic!("not opened again on {default}: {state:?}"));
        let taken = super::locked(&audio.shared).taken;
        std::thread::sleep(std::time::Duration::from_millis(200));
        audio.push(&[]);
        let playing = super::locked(&audio.shared).taken - taken;
        assert!(playing >= 4, "and plays: {playing} buffers in 200 ms");
        eprintln!("the output played again {} ms after its device went", moved / 1_000_000);
        assert!(DEVICES_GONE.load(Ordering::Relaxed) > changes, "Core Audio said so");
        assert!(moved < 900_000_000, "sooner than the watch's second: {moved} ns");
    }
}
