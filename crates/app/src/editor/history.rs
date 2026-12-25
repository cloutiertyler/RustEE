//! The states undo and redo keep, with the bytes two neighbours share held once.
//!
//! The original's interface keeps at most 100 actions to undo, dropping the oldest past that
//! (`EEUserInterface::ProcessActions` 006608d7) **[sure]**, though none of the editor's is ever
//! among them (`notes/scenario-editor.md` 3.8). The port keeps as many whole states
//! ([`super::tools::UNDO_DEPTH`]). A map's chunk is some 51 bytes a tile (46 and five a vertex),
//! and the file's own copy may hold another: 3.3 MB for 256 tiles a side and 53 MB for the
//! format's largest, 1,024, so a hundred plain copies would take 670 MB and 10.7 GB. An edit
//! changes a few rows or one record, so each chunk is kept in blocks of [`BLOCK_BYTES`], and a
//! block the state before also has is that state's.

use std::sync::Arc;

/// A block's bytes: under 100 tiles' worth, so a brush's square takes a block or two a row.
const BLOCK_BYTES: usize = 4096;

/// The bytes the history's states may hold of their own, all together, beside one whole state
/// **[port: the original counts actions only; new maps made one after another share nothing]**.
pub(super) const HISTORY_BYTES_MAX: usize = 512 << 20;

/// A run of bytes as a state keeps it.
#[derive(Clone, Debug, Default)]
pub(super) struct Kept {
    blocks: Vec<Arc<[u8]>>,
    length: usize,
    /// The bytes of the blocks made for this run, not shared with the one it was kept after.
    own: usize,
}

impl Kept {
    /// `bytes`, sharing with `before` each block that is the same there.
    pub(super) fn of(bytes: &[u8], before: Option<&Kept>) -> Kept {
        let mut own = 0;
        let blocks: Vec<Arc<[u8]>> = bytes
            .chunks(BLOCK_BYTES)
            .enumerate()
            .map(|(at, block)| {
                let same = before.and_then(|b| b.blocks.get(at)).filter(|b| b[..] == *block);
                same.cloned().unwrap_or_else(|| {
                    own += block.len();
                    Arc::from(block)
                })
            })
            .collect();
        assert!(own <= bytes.len(), "no more than the run");
        assert_eq!(blocks.len(), bytes.len().div_ceil(BLOCK_BYTES), "every byte in a block");
        Kept { blocks, length: bytes.len(), own }
    }

    /// The bytes again.
    pub(super) fn bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(self.length);
        self.blocks.iter().for_each(|block| bytes.extend_from_slice(block));
        assert_eq!(bytes.len(), self.length, "every byte");
        assert!(self.own <= self.length, "no more than the run");
        bytes
    }

    /// The bytes this run alone was made of.
    pub(super) fn own(&self) -> usize {
        assert!(self.own <= self.length, "no more than the run");
        assert!(self.blocks.len() <= self.length, "no empty block");
        self.own
    }
}

#[cfg(test)]
mod tests {
    use super::{BLOCK_BYTES, Kept};
    use std::sync::Arc;

    /// A run kept after another comes back byte for byte, and holds of its own only the blocks
    /// that changed; one kept after a longer or shorter run does too.
    #[test]
    fn a_run_shares_the_blocks_that_did_not_change() {
        let first: Vec<u8> =
            (0..BLOCK_BYTES * 3 + 10).map(|at| u8::try_from(at % 251).unwrap()).collect();
        let before = Kept::of(&first, None);
        assert_eq!((before.own(), before.bytes()), (first.len(), first.clone()), "all its own");
        let mut second = first.clone();
        second[BLOCK_BYTES + 5] ^= 1;
        let after = Kept::of(&second, Some(&before));
        assert_eq!((after.own(), after.bytes()), (BLOCK_BYTES, second), "one block");
        assert!(Arc::ptr_eq(&before.blocks[0], &after.blocks[0]), "the first held once");
        let short = Kept::of(&first[..BLOCK_BYTES * 2], Some(&before));
        assert_eq!((short.own(), short.bytes().len()), (0, BLOCK_BYTES * 2), "cut at a block");
        assert_eq!(Kept::of(&[], Some(&before)).bytes(), [], "nothing");
    }
}
