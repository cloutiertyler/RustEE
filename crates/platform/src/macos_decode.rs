//! Decoding a compressed sound file held in memory (the campaigns' MP3 voices) through the
//! system's codecs: AudioToolbox's audio file reader over callbacks into the bytes, wrapped as an
//! extended audio file that converts to signed 16-bit stereo at the asked rate. Bytes in,
//! samples out; nothing is decided here.

use std::ffi::c_void;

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

/// `AudioBufferList` with one buffer: its `AudioBuffer` is aligned for the data pointer, so
/// it starts eight bytes in.
#[repr(C)]
struct BufferList {
    count: u32,
    padding: u32,
    channels: u32,
    bytes: u32,
    data: *mut c_void,
}

type ReadProc = extern "C" fn(*mut c_void, i64, u32, *mut c_void, *mut u32) -> i32;
type SizeProc = extern "C" fn(*mut c_void) -> i64;

#[link(name = "AudioToolbox", kind = "framework")]
unsafe extern "C" {
    fn AudioFileOpenWithCallbacks(
        client: *mut c_void,
        read: ReadProc,
        write: *const c_void,
        get_size: SizeProc,
        set_size: *const c_void,
        type_hint: u32,
        file: *mut *mut c_void,
    ) -> i32;
    fn AudioFileClose(file: *mut c_void) -> i32;
    fn ExtAudioFileWrapAudioFileID(file: *mut c_void, writing: u8, out: *mut *mut c_void) -> i32;
    fn ExtAudioFileSetProperty(file: *mut c_void, id: u32, size: u32, data: *const c_void) -> i32;
    fn ExtAudioFileRead(file: *mut c_void, frames: *mut u32, buffers: *mut BufferList) -> i32;
    fn ExtAudioFileDispose(file: *mut c_void) -> i32;
}

/// `kAudioFormatLinearPCM`, signed and packed; `kExtAudioFileProperty_ClientDataFormat`;
/// `kAudioFileMP3Type`.
const LINEAR_PCM: u32 = u32::from_be_bytes(*b"lpcm");
const SIGNED_PACKED: u32 = 4 | 8;
const CLIENT_FORMAT: u32 = u32::from_be_bytes(*b"cfmt");
const MP3_TYPE: u32 = u32::from_be_bytes(*b"MPG3");
/// Frames read a call, and the most a sound may decode to (ten minutes at 48 kHz).
const CHUNK_FRAMES: u32 = 4096;
const FRAMES_MAX: usize = 600 * 48_000;
/// `kAudioFileUnspecifiedError`-like refusal for a read past the end.
const READ_ERROR: i32 = -1;
const _: () = assert!(CHUNK_FRAMES > 0 && FRAMES_MAX > CHUNK_FRAMES as usize);

/// The reader's view of the file: the bytes.
struct Source<'a> {
    bytes: &'a [u8],
}

extern "C" fn read(
    client: *mut c_void,
    position: i64,
    wanted: u32,
    buffer: *mut c_void,
    got: *mut u32,
) -> i32 {
    // SAFETY: `client` is the `Source` that `decode` lends for the file's whole life, and the
    // system calls back only while `decode` runs.
    let source = unsafe { &*client.cast::<Source<'_>>() };
    assert!(!buffer.is_null() && !got.is_null(), "somewhere to read into");
    let Ok(start) = usize::try_from(position) else { return READ_ERROR };
    if start > source.bytes.len() {
        return READ_ERROR;
    }
    let count = (wanted as usize).min(source.bytes.len() - start);
    // SAFETY: the system gives a buffer of at least `wanted` bytes and a count to write; the
    // copy reads `count` bytes inside `source.bytes`.
    unsafe {
        core::ptr::copy_nonoverlapping(source.bytes.as_ptr().add(start), buffer.cast(), count);
        *got = u32::try_from(count).unwrap_or(0);
    }
    assert!(count <= wanted as usize, "no more than asked");
    assert!(start + count <= source.bytes.len(), "inside the file");
    0
}

extern "C" fn size(client: *mut c_void) -> i64 {
    // SAFETY: as in `read`.
    let source = unsafe { &*client.cast::<Source<'_>>() };
    let length = i64::try_from(source.bytes.len()).unwrap_or(i64::MAX);
    assert!(length >= 0, "a size");
    assert!(!client.is_null(), "the source lent");
    length
}

/// Decodes the MP3 `bytes` into interleaved signed 16-bit stereo at `rate` frames a second.
pub fn decode(bytes: &[u8], rate: u32) -> Result<Vec<i16>, crate::Error> {
    assert!(rate > 0, "a rate to decode at");
    assert!(rate <= 192_000, "a sound card's rate");
    let mut source = Source { bytes };
    let client: *mut c_void = (&raw mut source).cast();
    let mut file: *mut c_void = core::ptr::null_mut();
    // SAFETY: the callbacks read only `source`, which outlives the file (closed below).
    let opened = unsafe {
        AudioFileOpenWithCallbacks(
            client,
            read,
            core::ptr::null(),
            size,
            core::ptr::null(),
            MP3_TYPE,
            &raw mut file,
        )
    };
    if opened != 0 || file.is_null() {
        return Err(crate::Error::System);
    }
    assert!(!file.is_null(), "an open file");
    let mut extended: *mut c_void = core::ptr::null_mut();
    // SAFETY: `file` is open; the wrapper is disposed before the file is closed.
    let decoded = if unsafe { ExtAudioFileWrapAudioFileID(file, 0, &raw mut extended) } == 0 {
        let samples = read_all(extended, rate);
        // SAFETY: `extended` was made above and is not used after.
        unsafe { ExtAudioFileDispose(extended) };
        samples
    } else {
        Err(crate::Error::System)
    };
    // SAFETY: `file` is open and not used after.
    unsafe { AudioFileClose(file) };
    assert!(decoded.as_ref().is_ok_and(|s| s.len() % 2 == 0) || decoded.is_err(), "frames");
    assert!(!bytes.is_empty() || decoded.is_err(), "nothing decodes from nothing");
    decoded
}

/// Reads every frame of the open `extended` file as stereo 16-bit at `rate`.
fn read_all(extended: *mut c_void, rate: u32) -> Result<Vec<i16>, crate::Error> {
    assert!(rate > 0, "a rate to convert to");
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
    let length = u32::try_from(size_of::<Format>()).expect("a small struct");
    assert_eq!(length, 40, "AudioStreamBasicDescription's size");
    assert_eq!(size_of::<BufferList>(), 24, "AudioBufferList with one buffer's size");
    assert!(!extended.is_null(), "an open file");
    // SAFETY: `extended` is open and `format` lives across the call.
    let set = unsafe {
        ExtAudioFileSetProperty(extended, CLIENT_FORMAT, length, (&raw const format).cast())
    };
    if set != 0 {
        return Err(crate::Error::System);
    }
    let mut samples: Vec<i16> = Vec::new();
    let mut chunk = vec![0i16; CHUNK_FRAMES as usize * 2];
    for _ in 0..=FRAMES_MAX / CHUNK_FRAMES as usize {
        let mut frames = CHUNK_FRAMES;
        let mut list = BufferList {
            count: 1,
            padding: 0,
            channels: 2,
            bytes: CHUNK_FRAMES * 4,
            data: chunk.as_mut_ptr().cast(),
        };
        // SAFETY: the list's one buffer is `chunk`, `CHUNK_FRAMES` stereo frames long.
        let status = unsafe { ExtAudioFileRead(extended, &raw mut frames, &raw mut list) };
        if status != 0 {
            return Err(crate::Error::System);
        }
        if frames == 0 {
            break;
        }
        assert!(frames <= CHUNK_FRAMES, "no more than room for");
        assert_eq!(list.count, 1, "the one buffer");
        samples.extend_from_slice(&chunk[..(frames.min(CHUNK_FRAMES) as usize) * 2]);
    }
    assert!(samples.len() % 2 == 0, "whole stereo frames");
    assert!(samples.len() <= (FRAMES_MAX + CHUNK_FRAMES as usize) * 2, "a bounded sound");
    Ok(samples)
}
