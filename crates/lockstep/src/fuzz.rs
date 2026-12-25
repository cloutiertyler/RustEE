//! A small seeded generator and mutator for the malformed-input tests of the original's
//! network modules. A seed makes one sequence, byte for byte, so a failing case replays.
//! Test support only: no module of the simulation reads it.

#![allow(dead_code, clippy::cast_possible_truncation)]

extern crate std;
use std::vec::Vec;

/// A xorshift64* generator.
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Rng {
        // A zero state would stay zero.
        Rng(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1)
    }

    pub fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }

    /// A number below `limit`, which is not zero.
    pub fn below(&mut self, limit: u32) -> u32 {
        assert!(limit > 0, "a limit");
        u32::try_from(self.next() >> 33).unwrap() % limit
    }

    pub fn byte(&mut self) -> u8 {
        u8::try_from(self.next() >> 56).unwrap()
    }

    /// Random bytes, a length from zero to `length_max`.
    pub fn bytes(&mut self, length_max: u32) -> Vec<u8> {
        let length = self.below(length_max + 1);
        (0..length).map(|_| self.byte()).collect()
    }

    /// A byte that is often an edge value: the places length and width checks break.
    pub fn edge_byte(&mut self) -> u8 {
        const EDGES: [u8; 8] = [0, 1, 0x7f, 0x80, 0xfe, 0xff, 0x20, 0x10];
        if self.below(2) == 0 { self.byte() } else { EDGES[self.below(8) as usize] }
    }
}

/// `valid` with up to four edits: bytes replaced, a byte inserted or removed, the tail cut or
/// padded. Bad input a peer could send, one step from good input.
pub fn mutate(rng: &mut Rng, valid: &[u8]) -> Vec<u8> {
    let mut bytes = valid.to_vec();
    for _ in 0..=rng.below(4) {
        let at = if bytes.is_empty() { 0 } else { rng.below(u32::try_from(bytes.len()).unwrap()) };
        match rng.below(5) {
            0 | 1 if !bytes.is_empty() => bytes[at as usize] = rng.edge_byte(),
            2 => bytes.insert(at as usize, rng.edge_byte()),
            3 if !bytes.is_empty() => {
                bytes.remove(at as usize);
            }
            4 => bytes.truncate(at as usize),
            _ => bytes.extend(rng.bytes(8)),
        }
    }
    assert!(bytes.len() < 4096, "a bounded mutant");
    bytes
}

/// `valid` with up to six edits, any size: the damage the file readers see. Besides the byte
/// edits of [`mutate`], it overwrites a whole little-endian word with a boundary value, since
/// counts, offsets and sizes are the fields readers trust. There is no length cap.
pub fn mutate_file(rng: &mut Rng, valid: &[u8]) -> Vec<u8> {
    const WORDS: [u32; 10] =
        [0, 1, 2, 0xff, 0x100, 0xffff, 0x1_0000, 0x7fff_ffff, 0x8000_0000, 0xffff_ffff];
    let mut bytes = valid.to_vec();
    for _ in 0..=rng.below(6) {
        if bytes.is_empty() {
            bytes.extend(rng.bytes(8));
            continue;
        }
        let length = u32::try_from(bytes.len()).unwrap_or(u32::MAX);
        // Damage is likelier near the front, where the headers are.
        let at = if rng.below(2) == 0 { rng.below(length.min(256)) } else { rng.below(length) };
        let at = at as usize;
        match rng.below(7) {
            0 | 1 => bytes[at] = rng.edge_byte(),
            2 | 3 => {
                let word = if rng.below(4) == 0 {
                    rng.next() as u32
                } else {
                    WORDS[rng.below(10) as usize]
                };
                for (offset, byte) in word.to_le_bytes().iter().enumerate() {
                    if let Some(slot) = bytes.get_mut(at + offset) {
                        *slot = *byte;
                    }
                }
            }
            4 => bytes.insert(at, rng.edge_byte()),
            5 => {
                bytes.remove(at);
            }
            _ => bytes.truncate(at),
        }
    }
    bytes
}

/// Runs `check` on `seeds` damaged inputs: noise, mutants and cut copies of the `corpus`. A
/// panic is reported with the seed that makes the input, so it replays; the reader under test
/// must return an error for bad input, never panic.
pub fn cases(name: &str, seeds: u32, corpus: &[Vec<u8>], check: impl Fn(&[u8])) {
    assert!(seeds > 0, "some seeds");
    for seed in 0..seeds {
        let input = case(seed, corpus);
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| check(&input)));
        if result.is_err() {
            let head: Vec<u8> = input.iter().copied().take(48).collect();
            panic!("{name}: seed {seed} panicked on {} bytes starting {head:02x?}", input.len());
        }
    }
}

/// The input for `seed`: the same one every run.
pub fn case(seed: u32, corpus: &[Vec<u8>]) -> Vec<u8> {
    let mut rng = Rng::new(u64::from(seed) + 1);
    if corpus.is_empty() {
        return rng.bytes(512);
    }
    let valid = &corpus[rng.below(u32::try_from(corpus.len()).unwrap()) as usize];
    match rng.below(5) {
        0 => rng.bytes(256),
        1 => {
            let cut = rng.below(u32::try_from(valid.len()).unwrap() + 1);
            valid[..cut as usize].to_vec()
        }
        _ => mutate_file(&mut rng, valid),
    }
}
