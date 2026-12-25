//! The game's three movies decoded whole and checked against an installed decoder (FFmpeg 8.1,
//! used only as an oracle): every frame's planes hash to what the oracle's
//! `-f framehash -hash adler32 -pix_fmt yuv420p` printed (the digest below is FNV-1a over that
//! list), and the audio has the oracle's sample count and agrees within one step at loud
//! samples across each movie. Skipped without the user's install under `game/`.

use std::path::PathBuf;

/// A movie, its frame-hash digest from the oracle, and oracle samples (index, value).
struct Expected {
    name: &'static str,
    frames: u32,
    digest: u64,
    samples: u32,
    loud: [(u32, i16); 8],
}

const MOVIES: [Expected; 3] = [
    Expected {
        name: "Sierra.bik",
        frames: 270,
        digest: 0x7bdc_07c5_ec55_42fd,
        samples: 794_880,
        loud: [
            (88_320, 0),
            (176_659, 5),
            (265_574, 25_431),
            (353_382, 29_700),
            (442_301, -13_237),
            (531_088, 12_052),
            (618_935, 7_254),
            (706_606, -1_353),
        ],
    },
    Expected {
        name: "SSSI.bik",
        frames: 240,
        digest: 0xb6ba_4967_f6c1_c842,
        samples: 706_560,
        loud: [
            (78_897, -8_622),
            (157_266, 30_610),
            (236_330, 13_107),
            (314_216, -32_768),
            (392_956, -20_518),
            (471_664, -28_906),
            (550_704, -21_162),
            (629_134, -7_914),
        ],
    },
    Expected {
        name: "Empire Earth.bik",
        frames: 1471,
        digest: 0x71a2_7e4e_6a73_6b57,
        samples: 8_651_520,
        loud: [
            (963_208, -8_534),
            (1_923_549, -11_575),
            (2_884_065, 17_340),
            (3_846_006, -22_118),
            (4_807_962, 15_960),
            (5_767_933, 17_814),
            (6_729_598, 23_093),
            (7_690_498, 28_394),
        ],
    },
];

fn adler32(bytes: impl Iterator<Item = u8>) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    for byte in bytes {
        a = (a + u32::from(byte)) % 65_521;
        b = (b + a) % 65_521;
    }
    b << 16 | a
}

fn fnv(digest: &mut u64, word: u32) {
    for byte in word.to_le_bytes() {
        *digest ^= u64::from(byte);
        *digest = digest.wrapping_mul(0x100_0000_01b3);
    }
}

/// The cropped planes of the decoder's picture, in the oracle's order.
fn frame_hash(planes: &bink::video::Planes) -> u32 {
    let (width, height) = (planes.width as usize, planes.height as usize);
    let rows = |plane: &[u8], stride: u32, w: usize, h: usize| -> Vec<u8> {
        (0..h).flat_map(|y| plane[y * stride as usize..][..w].to_vec()).collect()
    };
    let mut bytes = rows(planes.luma, planes.luma_stride, width, height);
    bytes.extend(rows(planes.blue, planes.chroma_stride, width / 2, height / 2));
    bytes.extend(rows(planes.red, planes.chroma_stride, width / 2, height / 2));
    adler32(bytes.into_iter())
}

#[test]
fn the_movies_match_the_oracle() {
    let folder = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../game/installed/Empire Earth/Data/Movies");
    for expected in &MOVIES {
        let Ok(bytes) = std::fs::read(folder.join(expected.name)) else { return };
        let movie = bink::Movie::parse(&bytes).expect("a Bink movie");
        assert_eq!((movie.width, movie.height, movie.frames), (640, 480, expected.frames));
        let memory_bytes = bink::video::Decoder::memory_bytes(movie.width, movie.height);
        let mut memory = vec![0u8; memory_bytes as usize];
        let mut video =
            bink::video::Decoder::new(movie.width, movie.height, movie.revision, &mut memory)
                .expect("a decoder");
        let track = movie.tracks().next().expect("a track");
        let mut audio = bink::audio::Decoder::new(track).expect("an audio decoder");
        let mut samples = Vec::new();
        let mut buffer = vec![0i16; 1 << 18];
        let mut digest = 0xcbf2_9ce4_8422_2325u64;
        for number in 0..movie.frames {
            let frame = movie.frame(number).expect("a frame");
            video.decode(frame.video).expect("the video decodes");
            fnv(&mut digest, frame_hash(&video.planes()));
            if let Some(packet) = frame.audio[0] {
                let count = audio.decode(packet, &mut buffer).expect("the audio decodes");
                samples.extend_from_slice(&buffer[..count as usize]);
            }
        }
        assert_eq!(digest, expected.digest, "{}: every frame as the oracle's", expected.name);
        assert_eq!(samples.len(), expected.samples as usize, "{}", expected.name);
        for (index, value) in expected.loud {
            let got = samples[index as usize];
            assert!((i32::from(got) - i32::from(value)).abs() <= 1, "{}: {index}", expected.name);
        }
    }
}
