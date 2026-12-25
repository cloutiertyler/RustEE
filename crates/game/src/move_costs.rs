//! What a step of a unit's path search costs (`notes/movement.md` 2.4): the base 10 or 14 of
//! [`rts_engine::path::step_cost`] plus the original's own terms, read from the world as each
//! slice runs (`FUN_004a64b5` asks the search's goal modifier, else the default).
//!
//! **The rule.** A request's mode is 2 when the unit's class may enter deep water (class
//! `+0x5d7`), else 1 (`RequestUnitPath_004a1aff`); a mode 2 search, bounded or full, carries a
//! sea modifier (`EEAIBPGModifierSea` from `BoundedLocalPathSearch_004a24e1` and the re-plan of
//! `InstallDeliveredPath_004a2b29`, `EEAIPathGoalModifierSea` from `FUN_004a13ee`), and every other
//! search prices its steps by `DefaultUnitMoveCost_0041cfff`.
//!
//! **The default** (0041cfff, and the bounded search's own copy 004125dd, the same body). Unless
//! the step ends on the search's goal tile, every unit listed on the tile that is not the mover,
//! is a path obstacle (`class+0x606`), is not a foundation still to begin (unit slot 22), is not
//! a small one (collision radius `+0x244` under 1) of the mover's own group (`u+0x1c8`), and is
//! resting (its action Idle 5000 or AttackEnemyUnit 2001) adds 50, or 150 when it is large
//! (collision radius `+0x244` at least 1) and the mover small (inner sphere `class+0x474` under
//! 1). A large mover with a footprint radius (`u+0x2dc`) that does not walk through trees
//! (`class+0x617`) pays double unless the tiles that radius away below, above, left and right
//! (`OffsetTileInDirection_00632e7c` octants 4, 3, 1, 6) are each off the grid or have signed
//! byte 0 and a class it passes, the tile stepped onto being of the area the mover set out from
//! (`goal+0xa0`; the original asks the area of that tile, not of the four).
//!
//! **The sea** (`EEAIPathGoalModifierSea::GetMoveCost` 00412fe7 and the bounded search's
//! `EEAIBPGModifierSea::GetMoveCost` 004136b9, the same body when the goal's `+0xa2` is clear;
//! `FindLocalPath_004a1e11` sets it, [`Mover::search_locally`]). A resting ship is a unit other than the mover, standing
//! (speed exactly 0), on water (`class+0x5d4` bit 2), a path obstacle, and submerged (unit class
//! 10 or 27) exactly when the mover is, and not of the mover's group unless an aircraft carrier
//! (objects 0x7e and 0x7f). Its life is not asked: a ship going down counts until it is deleted.
//! So does a ship replaced by another this tick (an upgrade's, a priest's): killed, it stays on
//! its tile until the tick's deletions, while the new one is on no list until the tick's end
//! (`crate::unit_swaps::Remaining`). One listed on the step's tile multiplies the cost by 5.
//! Then, when the goal's `+0xa3` is set (`SetUnit_0041d67e`: unless the owner is a computer
//! player, `+0x9b4`, and the unit not a transport, `IsTransportContainerKind_00404b37`), every
//! tile within 1 of the step's tile (2 when the owner's epoch is past 9) other than the tile
//! stepped from that lists a resting ship multiplies it again, by 3 when it lies more than a tile
//! off on both axes, else by 2. Last, the tile's signed byte (`+0x14`, the shore's nearness):
//! with no footprint radius, a mover not in a group of two or more adds its size outside the box
//! three tiles round the goal (`SetGoalBounds_0041d6e6`, low sides held at 0); with one, the byte
//! is added and the cost doubles unless the byte is 0 and the four tiles at the radius are each
//! off the grid or deep water of byte 0 (path classes 1 and 10).
//!
//! The ring is skipped when the region table's (`+0x181724`, `crate::regions`) five cells under
//! the step's tile and the ring's four corners (`x ± r`, `y ± r`, divided by 3 as signed
//! integers) are each on the table and list no unit (`GridCellAt_Stride16_00414c3e` and an empty
//! vector, in the order centre, low-low, high-high, high-low, low-high; `goto` 004133ce past the
//! ring) **[sure]**. With a ring of two whose tiles span three cells on an axis, the cells
//! between the corners are not asked, so a ship listed only there is passed over; the port does
//! the same.
//!
//! The footprint radius is the unit's lane in its last group move (`u+0x2dc`, `Unit::lane`, set
//! by `EEActiveGroup::IssueMoveGoals_005db641`, or by a computer player's formation at sea,
//! 0045379a, `crate::computer::formation`). Unscripted
//! units (the port's own fallback) rest when their order is Idle **[port]**.

use crate::regions::REGION_TILES;
use crate::units::{Order, Unit};
use crate::world::World;
use core::cell::Cell;
use rts_engine::map::TILE_CLASS_COUNT;
use rts_engine::path::step_cost;

/// Tiles of the largest map, numbered `y · 512 + x`.
const MEMO_TILES: usize = (rts_engine::map::SIDE_MAX * rts_engine::map::SIDE_MAX) as usize;
const _: () = assert!(rts_engine::map::SIDE_MAX <= 512, "tiles numbered in nine bits an axis");

/// What a slice has priced of each tile under the default rule: the blockers' sum and whether
/// the footprint test doubles the step, which depend on the tile alone, not on the step into it
/// (`DefaultUnitMoveCost_0041cfff`). The world does not change while a slice runs, so a tile
/// priced again from another neighbour reads them back. Scratch, neither saved nor hashed.
#[derive(Debug)]
pub struct Memo {
    /// The slice each tile was last priced in, against [`Memo::slice`].
    stamps: [Cell<u32>; MEMO_TILES],
    /// The blockers' sum, shifted up a bit, and the doubling in bit 0.
    terms: [Cell<u32>; MEMO_TILES],
    slice: Cell<u32>,
}

impl Memo {
    /// Nothing priced.
    #[allow(clippy::large_stack_arrays, reason = "built once, as part of the path tables")]
    pub(crate) fn new() -> Memo {
        let memo = Memo {
            stamps: [const { Cell::new(0) }; MEMO_TILES],
            terms: [const { Cell::new(0) }; MEMO_TILES],
            slice: Cell::new(0),
        };
        assert_eq!(memo.slice.get(), 0, "no slice yet");
        memo
    }

    /// Starts a slice: every tile priced before is forgotten.
    pub(crate) fn begin(&self) {
        let next = self.slice.get().wrapping_add(1);
        if next == 0 {
            self.stamps.iter().for_each(|s| s.set(0));
            self.slice.set(1);
        } else {
            self.slice.set(next);
        }
        assert_ne!(self.slice.get(), 0, "a slice no stamp holds");
    }
}

/// A collision radius or inner sphere this large counts as large (`DAT_00825ffc`, 1.0 in the
/// user's `Empire Earth.exe`).
const LARGE: f32 = 1.0;
/// What a resting blocker adds to a step, and a large one in a small mover's way.
const BLOCKER: u32 = 50;
const LARGE_BLOCKER: u32 = 150;
/// The actions in which a blocker rests: Idle and AttackEnemyUnit (`0x7d1`).
const RESTING: [u16; 2] =
    [crate::behavior::action::IDLE, crate::behavior::action::ATTACK_ENEMY_UNIT];
/// How far round the goal the shore costs nothing (`SetGoalBounds_0041d6e6` with 3).
const GOAL_BOX: u32 = 3;
/// The widest ring of tiles a sea step looks at for ships: two tiles each way.
const RING_MAX: u32 = 2;
const RING_SIDE: usize = 2 * RING_MAX as usize + 1;
/// The transports' container kinds (`IsTransportContainerKind_00404b37`, `class+0x4b4`).
const TRANSPORTS: [i32; 4] = [0x10, 0x11, 0x12, 0x1d];
/// The submerged unit classes (`class+0x4b4` 10 and 27).
const SUBMERGED: [i32; 2] = [10, 27];
/// The path classes a footprint test on water accepts: deep water (1) and 10.
const DEEP: [u8; 2] = [1, 10];
/// The octant steps of the footprint test, in the original's order: octants 4, 3, 1, 6.
const SIDES: [(i32, i32); 4] = [(0, 1), (0, -1), (-1, 0), (1, 0)];
/// The port holds a step's cost under this, where the original's `int` would wrap past two
/// dozen ships round one tile **[port]**.
const COST_MAX: u64 = 1 << 20;

const _: () = assert!(BLOCKER < LARGE_BLOCKER && RING_SIDE == 5);
const _: () = assert!(COST_MAX < (u32::MAX / 2) as u64 / 1024, "a path of costs stays small");

/// A visit to a unit listed on a range of tiles: its slot, the unit, and the square it is listed
/// on (low corner and side).
type Visit<'v> = dyn FnMut(u32, &Unit, ((u32, u32), u32)) + 'v;

/// Which of the original's move costs prices a search's steps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Rule {
    /// `DefaultUnitMoveCost_0041cfff`, for mode 1 searches.
    Default,
    /// The sea modifiers, for mode 2 searches.
    Sea,
}

/// What pricing a step reads of the mover and its search, taken once a slice.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Mover {
    pub(crate) index: u32,
    pub(crate) rule: Rule,
    /// The search's goal tile.
    pub(crate) goal: (u32, u32),
    /// The class's inner collision sphere (`class+0x474`).
    pub(crate) sphere: f32,
    /// The footprint radius (`u+0x2dc`, `Unit::lane`).
    pub(crate) radius: u32,
    pub(crate) passes: [bool; TILE_CLASS_COUNT],
    pub(crate) passes_trees: bool,
    /// The area of the tile it stands on (`goal+0xa0`).
    pub(crate) area: u16,
    pub(crate) submerged: bool,
    /// Its group (`u+0x1c8`), [`crate::active_groups::NO_GROUP`] for none, and whether that has
    /// two or more members (its slot 6, the member count).
    pub(crate) group: u16,
    pub(crate) grouped: bool,
    /// The ring of tiles a sea step scans for ships (`goal+0xa3`): 0 for none, else 1 or 2.
    pub(crate) ring: u32,
}

impl Mover {
    /// What `FindLocalPath_004a1e11`'s own search changes: its mode follows the class's water
    /// bit, `water`, and its goal's `+0xa2`, set at 004a1f91, has the sea modifier take the
    /// branch without a footprint radius (00413ac9) and leave each ship on the ring unpriced:
    /// the multiplying is jumped over (00413a60 to 00413a94), so only a resting ship on the
    /// step's own tile costs.
    pub(crate) fn search_locally(&mut self, water: bool) {
        self.rule = if water { Rule::Sea } else { Rule::Default };
        if water {
            (self.radius, self.ring) = (0, 0);
        }
        assert!(self.rule != Rule::Sea || self.ring == 0, "no ring's price");
        assert!(self.ring <= RING_MAX, "a ring of at most two tiles");
    }
}

impl World<'_> {
    /// How unit `index`'s search toward `goal` prices its steps.
    pub(crate) fn step_mover(&self, index: u32, goal: (u32, u32)) -> Mover {
        let unit = self.units()[crate::map::index(index)];
        let class = self.class_of(&unit);
        let kind = self.kind(unit.owner, unit.class);
        let deep = kind.passes[usize::from(rts_engine::map::TILE_CLASS_DEEP_WATER)];
        let computer = self
            .computer_state
            .cost_reduction
            .get(usize::from(unit.owner))
            .copied()
            .flatten()
            .is_some()
            || self.computer_stands(unit.owner);
        let scans = !computer || TRANSPORTS.contains(&class.unit_class);
        let epoch = self.player(unit.owner).map_or(0, |p| p.epoch);
        let ring = match (scans, epoch > 9) {
            (false, _) => 0,
            (true, false) => 1,
            (true, true) => RING_MAX,
        };
        let grouped = deep
            && unit.group != crate::active_groups::NO_GROUP
            && self.group_members(unit.group).1 >= 2;
        let mover = Mover {
            index,
            rule: if deep { Rule::Sea } else { Rule::Default },
            goal,
            sphere: class.inner_collision_sphere,
            radius: u32::from(unit.lane),
            passes: kind.passes,
            passes_trees: kind.passes_trees,
            area: self.area_at(unit.tile()),
            submerged: SUBMERGED.contains(&class.unit_class),
            group: unit.group,
            grouped,
            ring,
        };
        assert!(mover.ring <= RING_MAX, "a ring of at most two tiles");
        assert!(mover.sphere.is_finite(), "a class's sphere");
        mover
    }

    /// The cost of `mover`'s step from tile `from` to its neighbour `to`.
    pub(crate) fn step_price(&self, mover: &Mover, from: (u32, u32), to: (u32, u32)) -> u32 {
        let price = match mover.rule {
            Rule::Default => self.default_price(mover, from, to),
            Rule::Sea => self.sea_price(mover, from, to),
        };
        assert!(price >= step_cost(from, to), "terms only add");
        assert!(u64::from(price) <= COST_MAX, "held small");
        price
    }

    /// [`World::step_price`] within a slice, the default rule's terms of each tile taken from
    /// `memo` once priced ([`Memo`]); the same price.
    pub(crate) fn step_price_in_slice(
        &self,
        mover: &Mover,
        (from, to): ((u32, u32), (u32, u32)),
        memo: &Memo,
    ) -> u32 {
        if mover.rule != Rule::Default {
            return self.step_price(mover, from, to);
        }
        let at = crate::map::index(to.1 * 512 + to.0);
        let terms = if memo.stamps[at].get() == memo.slice.get() {
            memo.terms[at].get()
        } else {
            let (blockers, doubled) = self.default_terms(mover, to);
            let terms = blockers << 1 | u32::from(doubled);
            memo.stamps[at].set(memo.slice.get());
            memo.terms[at].set(terms);
            terms
        };
        let price = (step_cost(from, to) + (terms >> 1)) << (terms & 1);
        assert!(price >= step_cost(from, to), "terms only add");
        assert!(u64::from(price) <= COST_MAX, "held small");
        price
    }

    /// `DefaultUnitMoveCost_0041cfff` (module docs).
    fn default_price(&self, mover: &Mover, from: (u32, u32), to: (u32, u32)) -> u32 {
        let (blockers, doubled) = self.default_terms(mover, to);
        let price = step_cost(from, to) + blockers;
        if doubled { price * 2 } else { price }
    }

    /// The default rule's terms of a step onto `to`: the resting blockers' sum and whether the
    /// footprint test doubles the step.
    fn default_terms(&self, mover: &Mover, to: (u32, u32)) -> (u32, bool) {
        let mut price = 0u32;
        if to != mover.goal {
            self.listed_on_tile(to, &mut |at, unit, _| {
                let class = self.class_of(unit);
                let own = unit.group != crate::active_groups::NO_GROUP
                    && unit.group == mover.group
                    && unit.collision_radius < LARGE;
                let waiting = crate::sight::waiting_to_begin(unit);
                let blocks = at != mover.index && class.path_obstacle && !waiting;
                if blocks && !own && resting(unit) {
                    let large = unit.collision_radius >= LARGE && mover.sphere < LARGE;
                    price += if large { LARGE_BLOCKER } else { BLOCKER };
                }
            });
        }
        if mover.sphere < LARGE || mover.radius == 0 || mover.passes_trees {
            return (price, false);
        }
        // The area asked is the step's own tile's, each time (0041d1cb, 0041d24c, 0041d2cd,
        // 0041d342 push the tile stepped onto, not the one at the radius).
        let same_area = self.area_at(to) == mover.area;
        let open = |tile: rts_engine::map::Tile, _: (u32, u32)| {
            tile.value == 0 && mover.passes[usize::from(tile.class)] && same_area
        };
        assert!(to.0 < 512 && to.1 < 512, "a tile of the largest map");
        (price, !self.sides_open(to, mover.radius, &open))
    }

    /// The sea modifiers' `GetMoveCost` (module docs).
    fn sea_price(&self, mover: &Mover, from: (u32, u32), to: (u32, u32)) -> u32 {
        let ring =
            if mover.ring != 0 && self.ring_cells_empty(to, mover.ring) { 0 } else { mover.ring };
        let ships = self.resting_ships(mover, to, ring);
        let centre = crate::map::index(RING_MAX);
        let mut price = u64::from(step_cost(from, to));
        if ships[centre][centre] {
            price *= 5;
        }
        // Without the goal's `+0xa3` there is no ring, only the step's own tile.
        let side = if ring == 0 { 0 } else { crate::map::index(2 * ring + 1) };
        let low = crate::map::index(RING_MAX - ring);
        for (dx, column) in ships.iter().enumerate().skip(low).take(side) {
            for (dy, ship) in column.iter().enumerate().skip(low).take(side) {
                let (x, y) = (offset(to.0, dx), offset(to.1, dy));
                if !*ship || (x, y) == (Some(from.0), Some(from.1)) {
                    continue;
                }
                let far = dx.abs_diff(centre) > 1 && dy.abs_diff(centre) > 1;
                price = (price * if far { 3 } else { 2 }).min(COST_MAX);
            }
        }
        let value = u64::from(self.map().value(to.0, to.1).unsigned_abs());
        if mover.radius == 0 {
            if value != 0 && !mover.grouped && outside_goal_box(to, mover.goal) {
                price += value;
            }
        } else {
            let deep = |tile: rts_engine::map::Tile, _: (u32, u32)| {
                tile.value == 0 && DEEP.contains(&tile.class)
            };
            if value != 0 || !self.sides_open(to, mover.radius, &deep) {
                price = (price + value) * 2;
            }
        }
        let price = price.min(COST_MAX);
        assert!(price >= 10, "at least a straight step");
        u32::try_from(price).expect("held under the bound")
    }

    /// Whether the region cells under `to` and the four corners of its ring of `ring` tiles
    /// all list no unit, so the ring is not scanned (module docs).
    fn ring_cells_empty(&self, to: (u32, u32), ring: u32) -> bool {
        assert!((1..=RING_MAX).contains(&ring), "a ring to scan");
        let (x, y) = (i32::try_from(to.0).expect("small"), i32::try_from(to.1).expect("small"));
        let r = i32::try_from(ring).expect("small");
        let cells = [(x, y), (x - r, y - r), (x + r, y + r), (x + r, y - r), (x - r, y + r)];
        let empty = cells.iter().all(|&(cx, cy)| {
            self.region_cell_empty(cx / REGION_TILES, cy / REGION_TILES) == Some(true)
                && !self.unit_swaps.remaining().any(|old| {
                    // A unit replaced this tick stays in its cell as it does on its tile.
                    let cell = |tile: u32| i32::try_from(tile).expect("small") / REGION_TILES;
                    let ((x, y), side) = old.square;
                    (cell(x)..=cell(x + side - 1)).contains(&(cx / REGION_TILES))
                        && (cell(y)..=cell(y + side - 1)).contains(&(cy / REGION_TILES))
                })
        });
        assert!(x >= 0 && y >= 0, "a tile of the map");
        empty
    }

    /// Which tiles of the ring of `ring` tiles round `to` list a resting ship (module docs), by
    /// offset from `to` plus [`RING_MAX`]; the centre is always looked at.
    fn resting_ships(
        &self,
        mover: &Mover,
        to: (u32, u32),
        ring: u32,
    ) -> [[bool; RING_SIDE]; RING_SIDE] {
        type Ships = [[bool; RING_SIDE]; RING_SIDE];
        let mut ships = [[false; RING_SIDE]; RING_SIDE];
        let mark = |((x0, y0), side): ((u32, u32), u32), ships: &mut Ships| {
            for x in x0..x0 + side {
                for y in y0..y0 + side {
                    let (dx, dy) = (i64::from(x) - i64::from(to.0), i64::from(y) - i64::from(to.1));
                    let reach = i64::from(ring);
                    if dx.abs() <= reach && dy.abs() <= reach {
                        let shift = i64::from(RING_MAX);
                        let at = |d: i64| usize::try_from(d + shift).expect("inside the ring");
                        ships[at(dx)][at(dy)] = true;
                    }
                }
            }
        };
        let low = (to.0.saturating_sub(ring), to.1.saturating_sub(ring));
        self.listed_in_box((low.0, low.1, to.0 + ring, to.1 + ring), &mut |at, unit, square| {
            let class = self.class_of(unit);
            let ship = at != mover.index
                && unit.speed == 0.0
                && crate::collision::on_water(class.unit_class)
                && class.path_obstacle
                && SUBMERGED.contains(&class.unit_class) == mover.submerged
                && !crate::ship_blockers::grouped_with(mover.group, unit);
            if !ship {
                return;
            }
            mark(square, &mut ships);
        });
        // The ships replaced this tick, the mover's own old one among them: it is another unit.
        for old in self.unit_swaps.remaining() {
            let class = self.kind(old.owner, old.class);
            let own = mover.group != crate::active_groups::NO_GROUP
                && old.group == mover.group
                && !crate::graphical_goals::CARRIERS.contains(&old.class);
            let ship = old.speed == 0.0
                && crate::collision::on_water(class.unit_class)
                && class.path_obstacle
                && SUBMERGED.contains(&class.unit_class) == mover.submerged;
            if ship && !own {
                mark(old.square, &mut ships);
            }
        }
        assert!(ring <= RING_MAX, "a ring that fits");
        ships
    }

    /// Whether each of the four tiles `radius` away from `at` below, above, left and right is off
    /// the grid or `open` (the footprint tests of both rules).
    fn sides_open(
        &self,
        at: (u32, u32),
        radius: u32,
        open: &dyn Fn(rts_engine::map::Tile, (u32, u32)) -> bool,
    ) -> bool {
        assert!(radius > 0, "only a footprint radius is tested");
        let reach = i64::from(radius);
        SIDES.iter().all(|(dx, dy)| {
            let x = u32::try_from(i64::from(at.0) + i64::from(*dx) * reach).ok();
            let y = u32::try_from(i64::from(at.1) + i64::from(*dy) * reach).ok();
            let tile = x.zip(y).and_then(|(x, y)| self.map().tile(x, y).map(|t| (t, (x, y))));
            tile.is_none_or(|(tile, xy)| open(tile, xy))
        })
    }

    /// [`World::listed_in_box`] for the one tile `to`, from the units the tiles anchor
    /// (`crate::anchors`): those anchored on it, and, where a block holds a unit of footprint
    /// above one, those anchored up to the widest footprint less one below it that cover it.
    /// Each must also be one the grid search over the same rectangle would meet
    /// ([`World::near_visits`]), so the units visited are those [`World::listed_in_box`]
    /// visits, in another order.
    fn listed_on_tile(&self, to: (u32, u32), visit: &mut Visit<'_>) {
        #[allow(clippy::cast_precision_loss, reason = "tiles and footprints under 512")]
        let (wide, low, high) = (
            self.contacts.footprint_max as f32 * 0.5 + 0.5,
            (to.0 as f32, to.1 as f32),
            ((to.0 + 1) as f32, (to.1 + 1) as f32),
        );
        let rectangle = ((low.0 - wide, low.1 - wide), (high.0 + wide, high.1 + wide));
        let reach = self.contacts.footprint_any_max - 1;
        let lowest = (to.0.saturating_sub(reach), to.1.saturating_sub(reach));
        let large = reach > 0 && self.anchors.large_in(lowest, to);
        let (x0, y0) = if large { lowest } else { to };
        for ay in y0..=to.1 {
            for ax in x0..=to.0 {
                let mut at = self.anchors.first(ay * 512 + ax);
                for _ in 0..self.unit_count {
                    if at == crate::lookup::NONE {
                        break;
                    }
                    let side = u32::from(self.hot[crate::map::index(at)].footprint);
                    let covers = ax + side > to.0 && ay + side > to.1;
                    if covers && self.near_visits(at, rectangle) {
                        let unit = &self.units[crate::map::index(at)];
                        let complex = crate::units::is_complex(self.class_of(unit), unit.class);
                        if !unit.deleted && complex && unit.listed != 0 {
                            visit(at, unit, ((ax, ay), side));
                        }
                    }
                    at = self.anchors.next(at);
                }
            }
        }
        assert!(x0 <= to.0 && y0 <= to.1, "anchors at or below the tile");
    }

    /// Calls `visit` with every unit, the dying ones too until they are deleted (neither cost
    /// asks a unit's life), listed on a tile of the inclusive range
    /// `(x0, y0, x1, y1)` (`notes/world.md` 3.3.1, `crate::contacts`), with the square it is
    /// listed on (its low corner and side, off-map tiles included), in no particular order. One
    /// made in this tick is on no list until its end (`World::place_queued_units`).
    fn listed_in_box(&self, (x0, y0, x1, y1): (u32, u32, u32, u32), visit: &mut Visit<'_>) {
        assert!(x0 <= x1 && y0 <= y1, "a range of tiles");
        #[allow(clippy::cast_precision_loss, reason = "tiles and footprints under 512")]
        let (wide, low, high) = (
            self.contacts.footprint_max as f32 * 0.5 + 0.5,
            (x0 as f32, y0 as f32),
            ((x1 + 1) as f32, (y1 + 1) as f32),
        );
        let rectangle = ((low.0 - wide, low.1 - wide), (high.0 + wide, high.1 + wide));
        // The hot record first, so the units that cover none of the tiles are never read.
        let covers = |_: u32, hot: &crate::lookup::Hot| {
            let (tx, ty, side) = (hot.tile % 512, hot.tile / 512, u32::from(hot.footprint));
            hot.tile != crate::contacts::END
                && tx <= x1
                && tx + side > x0
                && ty <= y1
                && ty + side > y0
        };
        self.each_near_kept(rectangle, &covers, &mut |at, unit| {
            let hot = &self.hot[crate::map::index(at)];
            // A simple object has no complex part (object `+0x30` null), so no move cost sees it.
            // Simple objects are those `crate::units::is_complex` says are not: classes whose
            // flag `+0x4b0` is 0, which `EEUnitClass::EEUnitClass` (0061c35b) takes from its
            // first argument, 0 exactly for ambients (0) and resources (1) in
            // `CreateUnitClassesFromDatabase_0062188d` (every other kind's own constructor,
            // `EEUCTransport` 006264f9, `EEUCLand` 00626540 and the rest, passes 1), unless the
            // object is 0xdf.
            // The hot record first: most units near cover none of the tiles.
            if hot.tile == crate::contacts::END {
                return;
            }
            let (tx, ty, side) = (hot.tile % 512, hot.tile / 512, u32::from(hot.footprint));
            let meets = tx <= x1 && tx + side > x0 && ty <= y1 && ty + side > y0;
            if !meets || unit.deleted || unit.listed == 0 {
                return;
            }
            if crate::units::is_complex(self.class_of(unit), unit.class) {
                visit(at, unit, ((tx, ty), side));
            }
        });
    }
}

/// Whether a blocker rests: in Idle or AttackEnemyUnit, or, unscripted, idle **[port]**.
fn resting(unit: &Unit) -> bool {
    let unscripted = unit.alive && unit.action == 0 && unit.order == Order::Idle;
    let resting = RESTING.contains(&unit.action) || unscripted;
    assert!(!resting || unit.action == 0 || RESTING.contains(&unit.action), "by its action");
    assert!(resting || !RESTING.contains(&unit.action), "an action that rests rests");
    resting
}

/// The coordinate at ring offset `d` (0 to 4) from `at`, if on the grid's side of zero.
fn offset(at: u32, d: usize) -> Option<u32> {
    assert!(d < RING_SIDE, "inside the ring");
    let shifted = i64::from(at) + i64::try_from(d).expect("small") - i64::from(RING_MAX);
    u32::try_from(shifted).ok()
}

/// Whether `tile` lies outside the box three tiles round `goal`, its low sides held at 0
/// (`SetGoalBounds_0041d6e6`, `FUN_0041da0d`).
fn outside_goal_box(tile: (u32, u32), goal: (u32, u32)) -> bool {
    let (low_x, low_y) = (goal.0.saturating_sub(GOAL_BOX), goal.1.saturating_sub(GOAL_BOX));
    let outside = tile.0 < low_x
        || tile.0 > goal.0 + GOAL_BOX
        || tile.1 < low_y
        || tile.1 > goal.1 + GOAL_BOX;
    assert!(outside || tile.0.abs_diff(goal.0) <= GOAL_BOX, "inside is near");
    outside
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::{Mover, Rule};
    use crate::behavior::action;
    use crate::world::World;
    use crate::world::tests::Fixture;
    use std::vec::Vec;

    /// Class 1 a small soldier and class 2 a large one, both land units that block paths.
    fn soldiers() -> Fixture {
        let mut fixture = Fixture::sized(32);
        for (class, sphere) in [(1, 0.5), (2, 1.5)] {
            let soldier = &mut fixture.classes[class];
            soldier.unit_class = 5;
            soldier.path_obstacle = true;
            soldier.inner_collision_sphere = sphere;
            soldier.passes[usize::from(crate::map::TILE_CLASS_DEEP_WATER)] = false;
        }
        fixture
    }

    /// Class 1 a ship (unit class 4, on water) and class 2 a submarine (10).
    fn ships() -> Fixture {
        let mut fixture = Fixture::sized(32);
        for (class, kind) in [(1, 4), (2, 10)] {
            let ship = &mut fixture.classes[class];
            ship.unit_class = kind;
            ship.path_obstacle = true;
            ship.inner_collision_sphere = 0.5;
        }
        fixture
    }

    /// A unit of `class` for player 1 standing on tile `(x, y)`, in `act`; its slot.
    fn place(world: &mut World<'_>, class: u16, (x, y): (u32, u32), act: u16) -> u32 {
        #[allow(clippy::cast_precision_loss, reason = "small tiles")]
        let id = world.spawn(1, class, x as f32 + 0.5, y as f32 + 0.5, None).unwrap();
        let index = world.index_of(id).unwrap();
        world.unit_mut(index).action = act;
        index
    }

    /// The units a tile's anchors give (`World::listed_on_tile`) are the units the grid search
    /// over the tile's box gives (`World::listed_in_box`), tile by tile, with buildings of
    /// footprint 3 (large) and 2 (small) among soldiers, after a move and a death.
    #[test]
    fn a_tiles_anchors_list_what_the_grid_lists() {
        let mut fixture = soldiers();
        for (class, size, sphere) in [(3usize, 3u32, 1.5f32), (4, 2, 0.5)] {
            let building = &mut fixture.classes[class];
            (building.unit_class, building.tile_size) = (2, size);
            (building.path_obstacle, building.inner_collision_sphere) = (true, sphere);
        }
        let mut world = fixture.world(1);
        let mut placed = Vec::new();
        for (class, tile) in [(1, (30, 30)), (2, (31, 30)), (3, (33, 33)), (4, (28, 34))] {
            placed.push(place(&mut world, class, tile, action::IDLE));
        }
        for x in 26..36u32 {
            placed.push(place(&mut world, 1, (x, 29), action::IDLE));
        }
        world.relocate(placed[0], 31.3, 31.6);
        let dying = placed[5];
        world.unit_mut(dying).hit_points = 0;
        world.kill(dying);
        world.check_lookups();
        let mut compared = 0;
        for y in 24..40u32 {
            for x in 24..40u32 {
                let (mut grid, mut anchors) = (Vec::new(), Vec::new());
                world.listed_in_box((x, y, x, y), &mut |at, _, square| grid.push((at, square)));
                world.listed_on_tile((x, y), &mut |at, _, square| anchors.push((at, square)));
                grid.sort_unstable();
                anchors.sort_unstable();
                assert_eq!(anchors, grid, "tile ({x}, {y})");
                compared += grid.len();
            }
        }
        assert!(compared > 20, "units met: {compared}");
    }

    /// A unit made in a tick stands on its spot, but nothing that reads the tiles' lists meets
    /// it until the tick's end (`QueueUnitForWorldAdd_0053b8e7` from `CreateUnitAtTile`,
    /// `RelistUnitsAfterRestore_005313d6` from `FlushQueuedPlacements`): not the list itself, not
    /// a search round a point, and not a step's price, which it raises by 50 from then on
    /// (`DefaultUnitMoveCost_0041cfff`).
    #[test]
    fn a_unit_made_in_a_tick_is_met_from_its_end() {
        let mut fixture = soldiers();
        let mut world = fixture.world(1);
        let mover = place(&mut world, 1, (32, 32), action::IDLE);
        world.added.ticking = true;
        let made = place(&mut world, 1, (33, 32), action::IDLE);
        let m = world.step_mover(mover, (42, 42));
        let met = |world: &World<'_>| {
            let mut listed = crate::lookup::tile_units();
            let on_tile = world.listed_on((33, 32), &mut listed);
            let mut near = 0;
            world.each_near(crate::lookup::around((33.5, 32.5), 0.5), &mut |at, _| {
                near += u32::from(at == made);
            });
            (on_tile, near, world.step_price(&m, (32, 32), (33, 32)))
        };
        assert_eq!(met(&world), (0, 0, 10), "not met in its tick");
        assert_eq!(world.place_queued_units(), 1);
        assert_eq!(met(&world), (1, 1, 60), "met from its end");
    }

    /// `DefaultUnitMoveCost_0041cfff`: a resting obstacle on the tile stepped to adds 50 (150
    /// when it is large and the mover small), summed over the tile's units, straight or
    /// diagonal; a busy one, a foundation, a simple object or the goal tile adds nothing.
    #[test]
    fn resting_units_cost_land_steps() {
        let mut fixture = soldiers();
        let mut world = fixture.world(1);
        let mover = place(&mut world, 1, (32, 32), action::IDLE);
        let blocker = place(&mut world, 1, (33, 32), action::IDLE);
        let m = world.step_mover(mover, (42, 42));
        assert_eq!(m.rule, Rule::Default, "a land unit");
        assert_eq!(world.step_price(&m, (32, 32), (33, 32)), 60, "straight past a resting one");
        assert_eq!(world.step_price(&m, (32, 33), (33, 32)), 64, "diagonal");
        assert_eq!(world.step_price(&m, (32, 32), (32, 33)), 10, "an empty tile");
        let goal = Mover { goal: (33, 32), ..m };
        assert_eq!(world.step_price(&goal, (32, 32), (33, 32)), 10, "the goal is free");
        world.unit_mut(blocker).action = action::ATTACK_ENEMY_UNIT;
        assert_eq!(world.step_price(&m, (32, 32), (33, 32)), 60, "attacking rests too");
        world.unit_mut(blocker).action = action::ADVANCE;
        assert_eq!(world.step_price(&m, (32, 32), (33, 32)), 10, "a walker is no blocker");
        world.unit_mut(blocker).action = action::IDLE;
        world.unit_mut(blocker).foundation = true;
        assert_eq!(world.step_price(&m, (32, 32), (33, 32)), 10, "nor a waiting foundation");
        world.unit_mut(blocker).begun = true;
        assert_eq!(world.step_price(&m, (32, 32), (33, 32)), 60, "a begun one costs");
        place(&mut world, 2, (34, 32), action::IDLE);
        place(&mut world, 1, (34, 32), action::IDLE);
        assert_eq!(world.step_price(&m, (33, 32), (34, 32)), 210, "150 and 50 summed");
        let large = Mover { sphere: 1.5, ..m };
        assert_eq!(world.step_price(&large, (33, 32), (34, 32)), 110, "large meets large");
        place(&mut world, 3, (35, 32), action::IDLE);
        assert_eq!(world.step_price(&m, (34, 32), (35, 32)), 10, "a tree is a simple object");
    }

    /// A resting member of the mover's own group costs nothing unless it is large; another
    /// group's costs as anyone's (`+0x1c8`, 0041d06b).
    #[test]
    fn a_groups_own_small_members_do_not_cost() {
        let mut fixture = soldiers();
        let mut world = fixture.world(1);
        let mover = place(&mut world, 1, (32, 32), action::IDLE);
        let small = place(&mut world, 1, (33, 32), action::IDLE);
        let large = place(&mut world, 2, (32, 33), action::IDLE);
        for index in [mover, small, large] {
            world.unit_mut(index).group = 1;
        }
        let m = world.step_mover(mover, (42, 42));
        assert_eq!((m.group, m.grouped), (1, false), "land units do not count the group");
        assert_eq!(world.step_price(&m, (32, 32), (33, 32)), 10, "a comrade");
        assert_eq!(world.step_price(&m, (32, 32), (32, 33)), 160, "a large one costs");
        world.unit_mut(small).group = 2;
        assert_eq!(world.step_price(&m, (32, 32), (33, 32)), 60, "another group's");
    }

    /// A ship's own group's standing ships are free to it, and in a group of two or more the
    /// shore's byte is not added (00412fe7's slot 6 of `+0x1c8`).
    #[test]
    fn a_fleet_prices_neither_its_ships_nor_the_shore() {
        let mut fixture = ships();
        let mut world = fixture.world(3);
        let mover = place(&mut world, 1, (32, 32), action::IDLE);
        let ship = place(&mut world, 1, (33, 32), action::IDLE);
        world.map.set_value(26, 26, -3);
        world.unit_mut(mover).group = 1;
        let alone = world.step_mover(mover, (52, 52));
        assert!(!alone.grouped, "a group of one");
        assert_eq!(world.step_price(&alone, (32, 32), (33, 32)), 100, "another's ship");
        assert_eq!(world.step_price(&alone, (25, 26), (26, 26)), 13, "the shore's byte");
        (world.unit_mut(ship).group, world.unit_mut(ship).group_rank) = (1, 1);
        let fleet = world.step_mover(mover, (52, 52));
        assert!(fleet.grouped, "a group of two");
        assert_eq!(world.step_price(&fleet, (32, 32), (33, 32)), 10, "its own ship");
        assert_eq!(world.step_price(&fleet, (25, 26), (26, 26)), 10, "no shore");
    }

    /// The default's footprint test: a large mover with a footprint radius pays double unless
    /// the tiles that far below, above, left and right are open land, the step within its area.
    #[test]
    fn a_footprint_doubles_a_step_by_the_shore() {
        let mut fixture = soldiers();
        let mut world = fixture.world(2);
        let mover = place(&mut world, 2, (32, 32), action::IDLE);
        let m = Mover { radius: 2, ..world.step_mover(mover, (42, 42)) };
        assert_eq!(world.step_price(&m, (32, 32), (33, 32)), 10, "open all round");
        // Only the area of the tile stepped onto is asked, not that of the four round it.
        let area = world.area_at((33, 32));
        world.map.set_area(33, 34, area + 1);
        assert_eq!(world.map.area(33, 34), area + 1, "another area below");
        assert_eq!(world.step_price(&m, (32, 32), (33, 32)), 10, "it is not asked");
        let stranger = Mover { area: area + 1, ..m };
        assert_eq!(world.step_price(&stranger, (32, 32), (33, 32)), 20, "off its own area");
        world.map.set_area(33, 34, area);
        world.map.set_value(33, 34, 3);
        assert_eq!(world.step_price(&m, (32, 32), (33, 32)), 20, "a signed byte below");
        let walker = Mover { passes_trees: true, ..m };
        assert_eq!(world.step_price(&walker, (32, 32), (33, 32)), 10, "trees' walkers skip it");
        let small = Mover { sphere: 0.5, ..m };
        assert_eq!(world.step_price(&small, (32, 32), (33, 32)), 10, "small movers skip it");
    }

    /// Within a slice the memo gives every step the price `step_price` gives, from any
    /// neighbour, first and again: a resting blocker, a doubled footprint step and an empty tile,
    /// straight and diagonal. A new slice forgets what the last priced.
    #[test]
    fn the_slice_memo_prices_as_the_step_does() {
        let mut fixture = soldiers();
        let mut world = fixture.world(2);
        let mover = place(&mut world, 2, (32, 32), action::IDLE);
        place(&mut world, 1, (34, 32), action::IDLE);
        world.map.set_value(33, 34, 3);
        let m = Mover { radius: 2, ..world.step_mover(mover, (42, 42)) };
        let memo = super::Memo::new();
        memo.begin();
        for to in [(33, 32), (34, 32), (33, 33), (31, 31)] {
            for from in [(to.0 - 1, to.1), (to.0 - 1, to.1 - 1), (to.0, to.1 + 1)] {
                for _ in 0..2 {
                    let memoized = world.step_price_in_slice(&m, (from, to), &memo);
                    assert_eq!(memoized, world.step_price(&m, from, to), "{from:?} to {to:?}");
                }
            }
        }
        let doubled = world.step_price_in_slice(&m, ((32, 32), (33, 32)), &memo);
        assert_eq!(doubled, 20, "the footprint's doubling kept");
        world.map.set_value(33, 34, 0);
        memo.begin();
        let fresh = world.step_price_in_slice(&m, ((32, 32), (33, 32)), &memo);
        assert_eq!(fresh, 10, "a new slice prices afresh");
    }

    /// The sea modifiers: a resting ship on the tile multiplies by 5 and every ring tile with
    /// one (the tile itself included, the tile stepped from not) by 2, or 3 two tiles off on
    /// both axes once the owner is past epoch 9; walkers, other depths and a computer's
    /// warships' rings do not count; the shore's signed byte is added away from the goal.
    #[test]
    fn ships_and_shores_cost_sea_steps() {
        let mut fixture = ships();
        let mut world = fixture.world(3);
        let mover = place(&mut world, 1, (32, 32), action::IDLE);
        let m = world.step_mover(mover, (52, 52));
        assert_eq!((m.rule, m.ring), (Rule::Sea, 1), "a ship scans a ring of one");
        assert_eq!(world.step_price(&m, (32, 32), (33, 32)), 10, "open water");
        let ship = place(&mut world, 1, (33, 32), action::IDLE);
        assert_eq!(world.step_price(&m, (32, 32), (33, 32)), 100, "five, then two");
        assert_eq!(world.step_price(&m, (33, 32), (32, 32)), 10, "the tile stepped from");
        assert_eq!(world.step_price(&m, (33, 33), (34, 33)), 20, "a ring neighbour");
        world.unit_mut(ship).speed = 0.5;
        assert_eq!(world.step_price(&m, (32, 32), (33, 32)), 10, "a ship under way");
        world.unit_mut(ship).speed = 0.0;
        let submarine = Mover { submerged: true, ..m };
        assert_eq!(world.step_price(&submarine, (32, 32), (33, 32)), 10, "other depths");
        world.players[1].epoch = 10;
        let late = world.step_mover(mover, (52, 52));
        assert_eq!(late.ring, 2, "a wider ring past epoch 9");
        assert_eq!(world.step_price(&late, (30, 29), (31, 30)), 42, "two off both ways: three");
        assert_eq!(world.step_price(&late, (30, 31), (31, 32)), 28, "two off one way: two");
        world.computer_state.cost_reduction[1] = Some(crate::scalar::X87::load(1.0));
        let computer = world.step_mover(mover, (52, 52));
        assert_eq!(computer.ring, 0, "a computer's warship scans no ring");
        assert_eq!(world.step_price(&computer, (32, 32), (33, 32)), 50, "only the five");
        world.map.set_value(26, 26, -3);
        assert_eq!(world.step_price(&m, (25, 26), (26, 26)), 13, "the shore's byte");
        let near = Mover { goal: (28, 29), ..m };
        assert_eq!(world.step_price(&near, (25, 26), (26, 26)), 10, "free near the goal");
    }

    /// A computer player a file's load has read is one before its first step: the paths its ships
    /// wait for are asked again under the load (`ReissuePendingPaths_004a3136`), where NeoEE's
    /// goal finds the player's computer (`+0x9b4`, `SetUnit_0041d67e` at 0041d6c3) and prices no
    /// ring. Its first step onto a tile of shore byte 20 beside a
    /// resting ship cost NeoEE's 30 and the port's 60 (hosted save 417's warship 040000af, which
    /// then went another way; NeoEE's own save of deathmatch 128 at tick 48,000 parted so too).
    #[test]
    fn a_loaded_computer_s_warship_prices_no_ring() {
        let mut fixture = ships();
        let mut world = fixture.world(3);
        let mover = place(&mut world, 1, (32, 32), action::IDLE);
        place(&mut world, 1, (34, 32), action::IDLE);
        world.players[1].epoch = 10;
        let person = world.step_mover(mover, (52, 52));
        world.map.set_value(33, 32, 20);
        assert_eq!(world.step_price(&person, (32, 32), (33, 32)), 40, "beside a resting ship");
        world.computer_state.loaded[1] = Some(crate::computer::loaded::Loaded::default());
        assert!(world.computer_stands(1) && !world.is_computer(1), "it stands, unstarted");
        let loaded = world.step_mover(mover, (52, 52));
        assert_eq!((person.ring, loaded.ring), (2, 0));
        assert_eq!(world.step_price(&loaded, (32, 32), (33, 32)), 30, "NeoEE's");
    }

    /// A ship upgraded this tick rests twice over in the original: the old one is dead, on its
    /// tile until the tick's deletions, and the new one on no list until the tick's end. So a
    /// step beside it later in the tick still costs double (mixed game 1120, tick 15,765: 20 onto
    /// (68, 56) beside a ship of another player's upgraded on (67, 56), and 28 diagonally onto
    /// (68, 55)), with nothing else near it in the region table. Under way, or in the mover's own
    /// group, it costs nothing; after the tick the new ship costs the same.
    #[test]
    fn a_ship_replaced_this_tick_still_rests_on_its_tile() {
        let cases = [(0.0, false, true), (0.5, false, false), (0.0, true, false)];
        for (speed, grouped, doubled) in cases {
            let mut fixture = ships();
            fixture.classes.resize(6, crate::classes::Class::default());
            (fixture.classes[4], fixture.classes[5]) = (fixture.classes[1], fixture.classes[1]);
            fixture.classes[5].hit_points += 10;
            let mut world = fixture.world(3);
            let mover = place(&mut world, 1, (34, 32), action::IDLE);
            let ship = place(&mut world, 4, (32, 32), action::IDLE);
            world.unit_mut(ship).speed = speed;
            if grouped {
                world.group_build(1, &[ship, mover]).unwrap();
            }
            let m = world.step_mover(mover, (52, 52));
            let expected = if doubled { (20, 28) } else { (10, 14) };
            let prices = |world: &World<'_>| {
                let onto = |to| world.step_price(&m, (34, 32), to);
                (onto((33, 32)), onto((33, 31)))
            };
            assert_eq!(prices(&world), expected, "before");
            world.added.ticking = true;
            world.convert_units(1, 4, 5);
            assert_eq!(world.units()[crate::map::index(ship)].class, 5, "upgraded");
            assert_eq!(world.units()[crate::map::index(ship)].listed, 0, "the new one waits");
            assert_eq!(prices(&world), expected, "the old one, speed {speed}, grouped {grouped}");
            let onto = world.step_price(&m, (33, 32), (32, 32));
            assert_eq!(onto, if doubled { 100 } else { 10 }, "onto its tile");
            if grouped {
                // Another group made in the freed slot is none of the old ship's.
                world.group_leave(mover);
                let slot = world.group_build(1, &[mover]).unwrap();
                assert_eq!(slot, m.group, "the same slot");
                let alone = world.step_mover(mover, (52, 52));
                assert_eq!(world.step_price(&alone, (34, 32), (33, 32)), 20, "company no more");
            }
        }
    }

    /// In the local search only a resting ship on the step's own tile costs, five times over:
    /// the flag FindLocalPath sets jumps over the ring's prices, the tile's own among them.
    #[test]
    fn a_local_search_prices_no_ring() {
        let mut fixture = ships();
        let mut world = fixture.world(3);
        let mover = place(&mut world, 1, (32, 32), action::IDLE);
        place(&mut world, 1, (33, 32), action::IDLE);
        let mut m = world.step_mover(mover, (52, 52));
        assert_eq!(world.step_price(&m, (33, 33), (34, 33)), 20, "a ring neighbour elsewhere");
        m.search_locally(true);
        assert_eq!(world.step_price(&m, (33, 33), (34, 33)), 10, "beside it");
        assert_eq!(world.step_price(&m, (32, 32), (33, 32)), 50, "onto its tile");
    }

    /// A dying ship at rest goes on costing the steps onto its tile until it is deleted: the
    /// original walks the tile's list and asks no unit's life (004136b9), and it stays listed
    /// while it sinks and rots.
    #[test]
    fn a_dying_ship_costs_until_it_is_deleted() {
        let mut fixture = ships();
        let mut world = fixture.world(3);
        let mover = place(&mut world, 1, (32, 32), action::IDLE);
        let m = world.step_mover(mover, (52, 52));
        let wreck = place(&mut world, 1, (33, 32), action::IDLE);
        let body = world.unit_mut(wreck);
        (body.alive, body.hit_points, body.action) = (false, 0, crate::death::UNIT_ROTTING);
        assert_eq!(world.step_price(&m, (32, 32), (33, 32)), 100, "as one afloat");
        world.unit_mut(wreck).deleted = true;
        assert_eq!(world.step_price(&m, (32, 32), (33, 32)), 10, "gone from the tile");
    }

    /// The ring is scanned only when one of the five region cells under the step's tile and
    /// the ring's corners lists a unit (`EEAIPathGoalModifierSea::GetMoveCost` 00412fe7): a
    /// ring of two round tile (34, 34) spans cells 10 to 12 on each axis, so a ship in cell
    /// (11, 10) alone is passed over; one more in corner cell (10, 10) has both counted.
    #[test]
    fn the_ring_asks_five_region_cells_first() {
        let mut fixture = ships();
        let mut world = fixture.world(5);
        let mover = place(&mut world, 1, (25, 26), action::IDLE);
        world.players[1].epoch = 10;
        let m = world.step_mover(mover, (52, 52));
        assert_eq!(m.ring, 2, "a ring of two");
        place(&mut world, 1, (34, 32), action::IDLE);
        assert_eq!(world.step_price(&m, (33, 34), (34, 34)), 10, "its cell is not asked");
        assert_eq!(world.region_cell_empty(10, 10), Some(true), "the corner's cell is empty");
        place(&mut world, 1, (32, 32), action::IDLE);
        assert_eq!(world.step_price(&m, (33, 34), (34, 34)), 60, "three, then two");
    }

    /// The sea's footprint test: with a footprint radius, a step doubles (after its byte) unless
    /// the byte is 0 and the four tiles at the radius are deep water of byte 0.
    #[test]
    fn a_footprint_keeps_ships_in_deep_water() {
        let mut fixture = ships();
        let mut world = fixture.world(4);
        let mover = place(&mut world, 1, (32, 32), action::IDLE);
        let m = Mover { radius: 1, ..world.step_mover(mover, (52, 52)) };
        assert_eq!(world.step_price(&m, (32, 32), (33, 32)), 20, "land round it");
        for (x, y) in [(33, 33), (33, 31), (32, 32), (34, 32)] {
            assert!(world.map.set_class(x, y, crate::map::TILE_CLASS_DEEP_WATER), "on the map");
        }
        assert_eq!(world.step_price(&m, (32, 32), (33, 32)), 10, "deep water round it");
        world.map.set_value(33, 32, -2);
        assert_eq!(world.step_price(&m, (32, 32), (33, 32)), 24, "its byte, then doubled");
    }
}
