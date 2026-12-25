//! Stage 6, flat areas (`EERMPIMCreateFlatMap`, `FUN_1000115e`; `notes/random_maps.md` 5.6).
//!
//! The clump machinery of the land stage (`crate::clumps`) again, with the flat class
//! (`EEFlatClumps`, vtable 100171c0): the budget `round(cells · PercentLand) · share ·
//! PercentFlat / count`, `FlatClumps` clumps turned by `FlatChaos`, but each record is built,
//! aimed and grown to completion (`FUN_1000779b`) before the next, there is no water border, and
//! a cell may turn flat only on the record's own land (`FUN_1001372f`). Its free and taken tests
//! read the flat grid alone, so water counts as free, and its slot 8 marks the cell flat before
//! the base's bookkeeping, so a flat neighbour with no free neighbour left leaves the frontier.
//! The flat cells' heights are later pinned to `FlatElevation`.
//!
//! A player's first clump also makes every allowed, not yet flat cell of its start box flat,
//! whoever's land it is (`EEFlatClumps::virtual_4` 1000881c, the land stage's stamp again).

use crate::clumps::CHAOS_MAX;
use crate::clumps::{Clumps, Field, Limits};
use crate::land::Owners;
use crate::positions::{Point, Starts};
use crate::random::round_ties_even;
use crate::settings::Generators;
use rts_engine::scalar::X87;

/// One record's flat growth.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Flat {
    pub cells: u32,
    pub clumps: u32,
    pub chaos: f32,
    /// `MaxLoopCount`: tries to aim and march a clump, and steps per march.
    pub loops: u32,
    /// `MaxIterationsClumpGrowth`: growth tries per cell of a clump.
    pub tries: u32,
}

impl Flat {
    /// No flat growth.
    pub const NONE: Flat = Flat { cells: 0, clumps: 1, chaos: 0.0, loops: 0, tries: 0 };
}

/// The flat class's own slots, for one record at a time.
struct FlatField<'a, 'b> {
    land: &'a Owners<'b>,
    flat: &'a mut [u8],
    /// The record's land owner value (`FUN_1001372f`: its id plus 1, or plus 0x400).
    owner: u16,
    players: usize,
    start_box: crate::catalog::StartBox,
}

impl FlatField<'_, '_> {
    fn at(&self, (x, y): (i32, i32)) -> Option<usize> {
        let stride = i32::try_from(self.land.shape.cells()).expect("small");
        let inside = self.land.shape.allowed(x, y);
        let index = inside.then(|| usize::try_from(y * stride + x).expect("non-negative"));
        assert!(index.is_none_or(|i| i < self.flat.len()));
        assert!(index.is_none() || x < stride);
        index
    }
}

impl Field for FlatField<'_, '_> {
    /// Slot 2 (1000894b): free, and the record's own land.
    fn acceptable(&mut self, _record: usize, cell: (i32, i32), _: &mut Generators) -> bool {
        let own = self.free(cell) && self.land.owner(cell.0, cell.1) == Some(self.owner);
        assert!(!own || self.owner != 0, "flat grows on land");
        own
    }

    /// Slot 6 (`FUN_10007ad5`): allowed and not flat.
    fn free(&self, cell: (i32, i32)) -> bool {
        let free = self.at(cell).is_some_and(|i| self.flat[i] == 0);
        assert!(!free || self.land.shape.allowed(cell.0, cell.1));
        free
    }

    /// Slot 5 (`FUN_10007a9d`): allowed and flat.
    fn taken(&self, cell: (i32, i32)) -> bool {
        let taken = self.at(cell).is_some_and(|i| self.flat[i] != 0);
        assert!(!taken || self.land.shape.allowed(cell.0, cell.1));
        taken
    }

    fn mark(&mut self, _record: usize, _clump: usize, cell: (i32, i32)) {
        let index = self.at(cell).expect("a flat cell is allowed");
        assert_eq!(self.flat[index], 0, "made flat once");
        self.flat[index] = 1;
    }

    fn started(&mut self, record: usize, _clump: usize, point: Point) {
        assert!(record < crate::positions::RECORDS_MAX);
        assert!(point.x.is_finite() && point.y.is_finite());
    }

    fn start_box(&self, record: usize, point: Point) -> Option<((i32, i32), (i32, i32))> {
        assert!(record < crate::positions::RECORDS_MAX);
        (record < self.players).then(|| crate::land::box_cells(point, self.start_box))
    }

    fn allowed(&self, (x, y): (i32, i32)) -> bool {
        let allowed = self.land.shape.allowed(x, y);
        assert!(!allowed || (x >= 0 && y >= 0));
        allowed
    }

    fn added_clump(&mut self, record: usize) {
        assert!(record < crate::positions::RECORDS_MAX);
        assert!(self.owner != 0);
    }

    fn marks_first(&self) -> bool {
        assert!(self.owner != 0);
        true
    }
}

/// Grows flat areas into `flat` (one byte per cell of the owners' grid, 1 for flat), record by
/// record in record order (`FUN_1000115e`): each record's clump object built and aimed from its
/// centre, then grown to completion.
pub fn grow_flat(
    land: &Owners<'_>,
    flat: &mut [u8],
    (starts, start_box): (&Starts, crate::catalog::StartBox),
    flats: &[Flat],
    generators: &mut Generators,
    frontier: &mut [(i32, i32)],
) -> Result<(), crate::script::Error> {
    assert_eq!(flat.len(), land.cells.len());
    assert!(frontier.len() >= flat.len(), "a cell joins a frontier once");
    assert!(flats.len() <= crate::positions::RECORDS_MAX);
    let grid = i32::try_from(land.shape.grid()).expect("small");
    for index in starts.record_indices() {
        let Some(plan) = flats.get(index) else { continue };
        let owner = crate::land::owner_value(index, starts.players);
        let mut field =
            FlatField { land, flat: &mut *flat, owner, players: starts.players, start_box };
        let count =
            usize::try_from(plan.clumps).expect("small").clamp(1, crate::clumps::CLUMPS_MAX);
        let per_clump = plan.cells / u32::try_from(count).expect("small");
        let size = crate::land::clump_size(per_clump);
        let limits = Limits { loops: plan.loops, tries: plan.tries, high: (grid, grid) };
        let point = starts.points[index];
        let shape = (count, per_clump, size);
        let mut clumps =
            Clumps::new(index, shape, plan.chaos, point, limits, &mut field, generators);
        clumps.grow_all(&mut field, generators, frontier);
        if clumps.overflowed() {
            return Err(crate::script::Error::TooLarge);
        }
    }
    assert!(flat.iter().all(|f| *f <= 1), "flat cells are flags");
    Ok(())
}

/// Each record's flat growth from the settings: `round(cells · PercentLand) · share ·
/// PercentFlat / count`, with the kind's `FlatClumps` and `FlatChaos`.
pub fn plan_flat(
    settings: &crate::settings::Settings<'_, '_>,
    starts: &Starts,
    allowed: u32,
    flats: &mut [Flat],
) -> Result<(), crate::script::Error> {
    let get = |name: &str| -> f32 {
        #[allow(clippy::cast_possible_truncation, reason = "script values are small")]
        settings.number(name).map_or(0.0, |v| v as f32)
    };
    // `(float)cells · PercentLand`, stored, then rounded (`FUN_1000115e` at its head).
    #[allow(clippy::cast_precision_loss, reason = "small grids")]
    let land = (X87::load(allowed as f32) * get("PercentLand")).store();
    let land = round_ties_even(f64::from(land)).max(0);
    #[allow(clippy::cast_precision_loss, reason = "small grids")]
    let land = land as f32;
    let (inner, outer) = crate::land::neutral_shares(settings, starts);
    // The players' share, `(1 − outer) − inner`, stored (100011e7).
    let players = (X87::load(1.0) - outer - inner).store();
    let (loops, tries) = crate::land::loops_and_tries(settings);
    let kinds = [
        (
            starts.players,
            X87::load(players),
            ["PlayerPercentFlat", "PlayerFlatClumps", "PlayerFlatChaos"],
        ),
        (
            starts.outer_neutrals,
            X87::load(outer),
            ["OuterNeutralPercentFlat", "OuterNeutralFlatClumps", "OuterNeutralFlatChaos"],
        ),
        (
            starts.inner_neutrals,
            X87::load(inner),
            ["InnerNeutralPercentFlat", "InnerNeutralFlatClumps", "InnerNeutralFlatChaos"],
        ),
    ];
    let mut at = 0usize;
    for (count, share, [percent, clumps, chaos]) in kinds {
        for _ in 0..count {
            #[allow(
                clippy::cast_precision_loss,
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "clamped"
            )]
            // `round(f32(land · share · PercentFlat / count))` on the x87 stack.
            let cells = (X87::load(land) * share * get(percent) / count as f32).store();
            #[allow(clippy::cast_sign_loss, reason = "clamped")]
            // Held to the map's cells first: a script's share can be far past 1.
            let cells = cells.clamp(0.0, allowed as f32);
            let cells = round_ties_even(f64::from(cells)).max(0) as u32;
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped")]
            let clumps = get(clumps).clamp(1.0, crate::clumps::CLUMPS_MAX as f32) as u32;
            flats[at] = Flat {
                cells,
                clumps,
                chaos: get(chaos).clamp(-CHAOS_MAX, CHAOS_MAX),
                loops,
                tries,
            };
            at += 1;
        }
    }
    assert_eq!(at, flats.len());
    assert!(flats.iter().all(|f| f.clumps >= 1 && f.chaos.is_finite()));
    assert!(land >= 0.0 && land <= allowed as f32 + 1.0);
    if flats.iter().any(|f| f.cells > allowed) {
        return Err(crate::script::Error::BadStatement);
    }
    Ok(())
}
