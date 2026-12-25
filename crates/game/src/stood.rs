//! Where a unit stood as a trigger took it off the map (the body's `+0xdc`, `+0xe0`, two
//! floats; `notes/triggers.md` 4.1).
//!
//! `EEComplexUnit::Reset` (005ecd26, at 005ecfdd) sets both words to the unset mark −10000.0
//! (`DAT_0082c730`), and `EEComplexUnit::Restore` (005e191d, step 8, `FUN_005e7b7d` at 005e227b)
//! reads them from a scenario's or a saved game's record. Object to area
//! (`ObjectToObject_005b32cb`, `crate::triggers`) writes them: an area whose anchor is unset
//! remembers each unit's position (its transform's translation, written only when it differs,
//! `FUN_005b4fb3` and `FUN_0040d29d`, or `FUN_004ac71b` for a building) before taking it off
//! the map, and an area whose anchor is negative (the built-in area 1) puts each unit off the map
//! back at that point. Teleport's caster stores its departure there too (`FUN_004ac57d`), which
//! `crate::calamity` keeps on the calamity too. `EESMArea::ContainsUnit` (005a9e1d) reads
//! them for a negative area: a unit is in it when its tile, each coordinate loaded as a float,
//! equals them.

/// The unset mark both words start at (`DAT_0082c730`, −10000.0).
pub const UNSET: f32 = -10_000.0;

const _: () = assert!(UNSET < 0.0, "below every point of a map");

/// The point, `(x, y)`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stood(pub f32, pub f32);

impl Default for Stood {
    fn default() -> Stood {
        Stood::NONE
    }
}

impl Stood {
    /// As `Reset` leaves a body.
    pub const NONE: Stood = Stood(UNSET, UNSET);

    /// Whether the point can be returned to: object to area tests the x word alone against the
    /// mark (`fcomp` at 005b3459 on `local_c4`).
    pub fn returns(self) -> bool {
        let returns = self.0 != UNSET;
        assert!(!returns || self != Stood::NONE, "the mark never returns");
        returns
    }

    /// Whether a unit on tile `(x, y)` (−10000 off the map) stands where this says: each
    /// coordinate loaded as a float (`fild`) and compared with the word (005a9e5e..005a9e7c).
    #[allow(clippy::cast_precision_loss, reason = "the original loads the tile with `fild`")]
    pub fn holds(self, (x, y): (i32, i32)) -> bool {
        let holds = x as f32 == self.0 && y as f32 == self.1;
        assert!(!holds || self.0.is_finite(), "only a finite point holds a tile");
        holds
    }
}
