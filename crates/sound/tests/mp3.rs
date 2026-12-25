//! The MP3 decoder against files it must read: small streams made with LAME (a tone sweep, noise
//! bursts and clicks, so long and short blocks and every Huffman table's regions occur) at each
//! of Layer III's MPEG-1 sampling rates, mono and stereo. Their expected samples are FFmpeg's
//! float decoding of the same files rounded to 16 bits, which this decoder matches to rounding
//! (FFmpeg's own 16-bit decoder differs by one least significant bit where it dithers); the test
//! pins ours exactly, and `dump` prints ours for a comparison.

/// Name, bytes, rate, channels, and the FNV-1a hash of the samples as 16-bit little-endian.
const FILES: [(&str, &[u8], u32, u8, u64); 5] = [
    ("a44s", include_bytes!("data/a44s.mp3"), 44_100, 2, 0x4fe0_e5e7_0bfe_7d75),
    ("b48s", include_bytes!("data/b48s.mp3"), 48_000, 2, 0xdd3d_81a2_717f_af07),
    ("c32s", include_bytes!("data/c32s.mp3"), 32_000, 2, 0x9cf3_a04b_de88_1b11),
    ("d44m", include_bytes!("data/d44m.mp3"), 44_100, 1, 0xa1c6_e2d3_6721_9e6d),
    ("e48m", include_bytes!("data/e48m.mp3"), 48_000, 1, 0x16fc_ce35_7888_38dd),
];

fn hash(samples: &[i16]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for byte in samples.iter().flat_map(|s| s.to_le_bytes()) {
        hash = (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

fn decode(file: &[u8]) -> (Vec<i16>, u32, u8) {
    let (mut samples, mut rate, mut channels) = (Vec::new(), 0, 0);
    let count = sound::mp3::frames(file, |pcm, info| {
        samples.extend_from_slice(pcm);
        (rate, channels) = (info.rate, info.channels);
    })
    .expect("a stream");
    assert_eq!(samples.len(), count as usize * 1152 * usize::from(channels));
    (samples, rate, channels)
}

/// Every file decodes whole, at its rate and channel count, to sound, and to the samples
/// pinned (FFmpeg's float decoding to 16 bits, to rounding: a hash needs the same rounding).
#[test]
fn files_decode() {
    for (name, file, rate, channels, expected) in FILES {
        let (samples, got_rate, got_channels) = decode(file);
        assert_eq!((got_rate, got_channels), (rate, channels), "{name}");
        assert!(samples.len() >= 1152 * 20 * usize::from(channels), "{name}: its frames");
        let peak = samples.iter().map(|s| s.unsigned_abs()).max().unwrap_or(0);
        assert!(peak > 5000, "{name}: a signal ({peak})");
        assert_eq!(hash(&samples), expected, "{name}: the samples FFmpeg's decoding rounds to");
    }
}

/// Prints each file's samples as hex lines, for comparing with another decoder:
/// `cargo test -p sound --test mp3 dump -- --ignored --nocapture`.
#[test]
#[ignore = "prints for comparison"]
fn dump() {
    for (name, file, ..) in FILES {
        let (samples, _, _) = decode(file);
        let hex: String = samples.iter().map(|s| format!("{:04x}", *s as u16)).collect();
        println!("PCM {name} {hex}");
    }
}
