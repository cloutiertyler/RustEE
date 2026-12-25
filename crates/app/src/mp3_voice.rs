//! MP3 files as the speaker plays them (`notes/sound.md` 7.2): the menus' music and the
//! campaigns' voices are MP3s, decoded into signed 16-bit stereo at the speaker's rate. The
//! decoder is `sound::mp3`, on every platform, so Windows and Linux hear what macOS does; a
//! stream it does not read (another layer or MPEG version) goes to the system's codecs where
//! the platform has them (`platform::decode_sound`).

/// The MP3 `bytes` as interleaved stereo samples at `rate` frames a second; `None` when
/// neither decoder reads them.
pub fn decode_sound(bytes: &[u8], rate: u32) -> Option<Vec<i16>> {
    assert!(rate > 0, "a rate to decode at");
    let samples = decode(bytes, rate).or_else(|| platform::decode_sound(bytes, rate).ok());
    assert!(samples.as_ref().is_none_or(|s| s.len() % 2 == 0), "whole stereo frames");
    samples
}

/// The hand-written decoder's stereo samples at `rate`.
fn decode(bytes: &[u8], rate: u32) -> Option<Vec<i16>> {
    let mut stereo: Vec<i16> = Vec::new();
    let mut source = 0;
    sound::mp3::frames(bytes, |pcm, info| {
        source = info.rate;
        if info.channels == 1 {
            stereo.extend(pcm.iter().flat_map(|s| [*s, *s]));
        } else {
            stereo.extend_from_slice(pcm);
        }
    })
    .ok()?;
    assert!(source > 0, "frames had a rate");
    assert_eq!(stereo.len() % 2, 0, "whole stereo frames");
    Some(resample(&stereo, source, rate))
}

/// Linear interpolation of interleaved stereo `samples` from `from` to `to` frames a second.
/// The same rate is returned as it is.
pub fn resample(samples: &[i16], from: u32, to: u32) -> Vec<i16> {
    assert!(from > 0 && to > 0, "rates");
    assert!(samples.len() % 2 == 0, "whole stereo frames");
    if from == to {
        return samples.to_vec();
    }
    let frames = samples.len() / 2;
    let out_frames = usize::try_from(frames as u64 * u64::from(to) / u64::from(from)).unwrap_or(0);
    let mut out = Vec::with_capacity(out_frames * 2);
    for n in 0..out_frames {
        // Position in source frames, with a 16-bit fraction.
        let position = n as u64 * u64::from(from) * 65_536 / u64::from(to);
        let (index, fraction) = ((position >> 16) as usize, (position & 0xffff) as i64);
        let next = (index + 1).min(frames - 1);
        for channel in 0..2 {
            let (a, b) =
                (i64::from(samples[index * 2 + channel]), i64::from(samples[next * 2 + channel]));
            let mixed = a + (((b - a) * fraction) >> 16);
            out.push(i16::try_from(mixed).unwrap_or(0));
        }
    }
    assert_eq!(out.len(), out_frames * 2, "a frame for each step");
    out
}

#[cfg(test)]
mod tests {
    use super::{decode_sound, resample};

    /// Resampling keeps the length in proportion and a ramp a ramp; the same rate is untouched.
    #[test]
    fn resampling() {
        let ramp: Vec<i16> = (0..480).flat_map(|n| [n * 10, -n * 10]).collect();
        assert_eq!(resample(&ramp, 48_000, 48_000), ramp);
        let down = resample(&ramp, 48_000, 24_000);
        assert_eq!(down.len(), ramp.len() / 2);
        assert_eq!(&down[..4], &[0, 0, 20, -20], "every second frame");
        let up = resample(&ramp, 24_000, 48_000);
        assert_eq!(up.len(), ramp.len() * 2);
        assert_eq!(&up[2..4], &[5, -5], "halfway between frames");
    }

    /// The user's menu music decodes at the speaker's rate with sound in it, as stereo; garbage
    /// does not decode.
    #[test]
    fn menu_music_decodes() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        assert!(decode_sound(&[7; 64], 44_100).is_none() || cfg!(target_os = "macos"));
        let Ok(bytes) = std::fs::read(root.join("game/data/sounds/eeintro.mp3")) else {
            eprintln!("no menu music; skipping");
            return;
        };
        let samples = decode_sound(&bytes, crate::speaker::RATE).expect("decoded");
        assert!(samples.len() > 44_100 * 2 * 10, "seconds of music");
        assert!(samples.iter().any(|s| s.unsigned_abs() > 1000), "audible");
    }

    /// On macOS, where the system's codec also reads MP3, the two decoders agree on the
    /// menu music to within a few least significant bits a sample on average.
    #[cfg(target_os = "macos")]
    #[test]
    fn agrees_with_the_system_decoder() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let Ok(bytes) = std::fs::read(root.join("game/data/sounds/eeintro.mp3")) else { return };
        let rate = crate::speaker::RATE;
        let ours = super::decode(&bytes, rate).expect("ours");
        let system = platform::decode_sound(&bytes, rate).expect("the system's");
        // The system's decoder may start a little later (encoder delay); find the shift.
        let shift = (0..4000usize).map(|s| s * 2).min_by_key(|s| {
            (0..4000).map(|i| (i64::from(ours[s + i]) - i64::from(system[i])).abs()).sum::<i64>()
        });
        let shift = shift.expect("a shift");
        let n = 44_100;
        let error: i64 =
            (0..n).map(|i| (i64::from(ours[shift + i]) - i64::from(system[i])).abs()).sum();
        eprintln!(
            "shift {shift}, mean error {} of {} / {}",
            error as f64 / n as f64,
            ours.len(),
            system.len()
        );
        assert!((error as f64 / n as f64) < 8.0, "the decoders agree");
    }

    /// Resampling nothing, one frame, the extremes of 16 bits and the widest ratios the
    /// speaker meets never panics, never overflows 16 bits and keeps the length in proportion.
    #[test]
    fn resampling_the_edges() {
        assert!(resample(&[], 44_100, 48_000).is_empty());
        assert!(resample(&[], 8_000, 48_000).is_empty());
        assert_eq!(resample(&[5, -5], 44_100, 48_000).len(), 2, "one frame");
        let loud: Vec<i16> =
            (0..2000).map(|n| if n % 4 < 2 { i16::MAX } else { i16::MIN }).collect();
        for (from, to) in [(32_000, 48_000), (48_000, 8_000), (8_000, 48_000), (44_100, 22_050)] {
            let out = resample(&loud, from, to);
            let frames = loud.len() as u64 / 2;
            assert_eq!(out.len() as u64, frames * u64::from(to) / u64::from(from) * 2);
        }
        assert!(decode_sound(&[], 44_100).is_none() || cfg!(target_os = "macos"));
        let mut noise = vec![0xffu8; 4000];
        noise[1] = 0xfb;
        let _ = decode_sound(&noise, 44_100);
    }
}
