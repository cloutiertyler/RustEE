//! The search for a citizen's next resource (`notes/citizens.md` 6.1): rings outward from the
//! old resource (or the citizen), each shuffled by the synchronized generator, the lowest score
//! below `2 · rings²` winning.
//!
//! Every candidate lies in the searcher's zone (`IsTileInUnitZone_004256be`, `crate::zones`).
//! A land search adds 400 to a resource whose approach point lies in another region than the
//! searcher (`GetRegionId_005f84d8`), and walks each tile's objects newest first, as the tile
//! lists hold them. At most `CANDIDATES_MAX` resources around the centre are considered, one for
//! every tile of the widest search.

use super::passes::Beside;
use super::places::{ANIMAL_FAMILY, FISH_FAMILY, RING_TILES_MAX, Ring};
use super::{Target, citizen};
use crate::scalar::X87;
use crate::units::Unit;
use crate::world::World;
use core::cell::Cell;

/// Rings `round(LOS × 5)` (`DAT_00825acc`), at most this many.
pub(crate) const RINGS_MAX: i32 = 64;
/// Resources around the centre one search considers: one on every tile of the widest search
/// about a resource of one tile, so a forest never crowds out the trees made after it.
pub(super) const CANDIDATES_MAX: usize = 16384;
/// The rings whose resources a search reads before it looks whether any farther one could win.
const NEAR_RINGS: i32 = 8;
/// What a land search adds to the score of a resource whose approach point lies in another
/// region than the searcher (`FindNearestResource` 005ff366: `add 0x190`).
const REGION_PENALTY: i64 = 400;
/// The Forage Bush's object, which matches only itself.
const FORAGE_BUSH: u16 = 55;

const _: () = assert!(4 * (16 + 2 * RINGS_MAX as usize) + 4 <= RING_TILES_MAX);

/// A resource near the centre the searcher may take: its unit index, its score before the region
/// penalty, its footprint corner and size, and the nearest and farthest rings (Chebyshev
/// distances from the centre's footprint) its footprint reaches.
#[derive(Clone, Copy, Debug)]
pub(super) struct Candidate {
    index: u32,
    score: i64,
    corner: (i16, i16),
    size: i16,
    near: i16,
    far: i16,
}

impl Candidate {
    /// Room for one.
    pub(super) const NONE: Candidate =
        Candidate { index: 0, score: 0, corner: (0, 0), size: 0, near: 0, far: 0 };
}

/// The Chebyshev distances from the box `(x, y, size)` to the nearest and farthest tiles of the
/// box `(cx, cy, extent)`; every distance between them is reached by some tile.
fn reach(((x, y), size): ((i32, i32), i32), ((cx, cy), extent): ((i32, i32), i32)) -> (i32, i32) {
    let gap = |low: i32, high: i32, from: i32, to: i32| (low - to).max(from - high).max(0);
    let near =
        gap(x, x + size - 1, cx, cx + extent - 1).max(gap(y, y + size - 1, cy, cy + extent - 1));
    let span = |low: i32, high: i32, from: i32, to: i32| (low - from).max(to - high).max(0);
    let far =
        span(x, x + size - 1, cx, cx + extent - 1).max(span(y, y + size - 1, cy, cy + extent - 1));
    assert!(near <= far, "the nearest tile is no farther than the farthest");
    assert!(near >= 0);
    (near, far)
}

/// The tiles of one ring some resource covers, by a hash of the tile: a tile whose bit is clear
/// is covered by none, so most of a ring's tiles are passed over at a look.
struct Covered([u64; 32]);

impl Covered {
    const BITS: i32 = 32 * 64;

    /// The word and bit of `tile`.
    fn bit((x, y): (i32, i32)) -> (usize, u64) {
        let at = (x + y * 37).rem_euclid(Self::BITS).unsigned_abs();
        (crate::map::index(at / 64), 1 << (at % 64))
    }

    /// Marks every tile of `candidate`'s footprint.
    fn mark(&mut self, candidate: &Candidate) {
        let (x, y) = (i32::from(candidate.corner.0), i32::from(candidate.corner.1));
        let size = i32::from(candidate.size);
        assert!((1..=16).contains(&size), "a footprint");
        for row in y..y + size {
            for column in x..x + size {
                let (word, bit) = Self::bit((column, row));
                self.0[word] |= bit;
            }
        }
        let (word, bit) = Self::bit((x, y));
        assert!(self.0[word] & bit != 0, "the corner is marked");
    }

    /// Whether a footprint marked may cover `tile`.
    fn may_hold(&self, tile: (i32, i32)) -> bool {
        let (word, bit) = Self::bit(tile);
        self.0[word] & bit != 0
    }
}

/// What a search looks for: around `center` (a unit index), like `model` (a unit index), of
/// resource type `kind`, over `rings` rings; `animals` admits the forest animals.
#[derive(Clone, Copy)]
pub(crate) struct Search {
    pub(crate) center: u32,
    pub(crate) model: Option<u32>,
    pub(crate) kind: i32,
    pub(crate) rings: i32,
    pub(crate) animals: bool,
    /// The same gatherer searching on, with nothing moved since: what its last search found of
    /// the free tiles still holds (`super::passes`).
    pub(crate) again: bool,
}

impl World<'_> {
    /// Whether `candidate` is the same kind of resource as `model` (`FUN_005fee64`): any type
    /// matches kind 1; food matches only like food (Farm with Farm, animal or fish with animal
    /// or fish, Forage Bush with Forage Bush); other types by resource type. Forest animals
    /// only with `animals`.
    fn matches_kind(
        &self,
        candidate: &Unit,
        model: Option<&Unit>,
        kind: i32,
        animals: bool,
    ) -> bool {
        let class = self.class_of(candidate);
        let model_class = model.map(|m| (m.class, self.class_of(m).family));
        let wild = |family: i32| family == ANIMAL_FAMILY || family == FISH_FAMILY;
        let like = kind == 1
            || (kind == 2
                && model_class.is_some_and(|m| m.0 == crate::units::FARM)
                && candidate.class == crate::units::FARM)
            || (model_class.is_some_and(|m| wild(m.1)) && wild(class.family))
            || (model_class.is_some_and(|m| m.0 == FORAGE_BUSH) && candidate.class == FORAGE_BUSH)
            || (kind != 2 && self.resource_type_of(candidate) == kind);
        let matches = like && (animals || class.family != ANIMAL_FAMILY);
        assert!(!matches || animals || class.family != ANIMAL_FAMILY);
        assert!(!matches || like);
        matches
    }

    /// Whether `searcher` may gather `candidate` at all (`CanGatherTarget` 00616255 with its last
    /// two arguments clear): the candidate's tile is explored by its owner, and it suits
    /// ([`World::gatherable_unseen`]).
    pub(crate) fn gatherable(&self, searcher: &Unit, candidate: &Unit) -> bool {
        self.gatherable_unseen(searcher, candidate)
            && self.explored(searcher.owner, candidate.tile())
    }

    /// `CanGatherTarget` (00616255) without the explored test, as a trigger's order asks it
    /// (`OrderObjectToObject_005b1f5b` at 005b2791, its fourth argument 1): it can carry, and something of a type 2 to 6 is left; then by the searcher's
    /// unit class ([`World::citizen_may_gather`], [`World::boat_may_gather`]), any other class
    /// gathering nothing.
    pub(crate) fn gatherable_unseen(&self, searcher: &Unit, candidate: &Unit) -> bool {
        let gatherable = candidate.amount > 0 && self.gatherable_kind(searcher, candidate);
        assert!(!gatherable || candidate.amount > 0, "something left");
        gatherable
    }

    /// `CanGatherTarget` (00616255) with its last argument set, as a trained citizen's rally asks
    /// it (0062554d): whatever is left of the candidate, its own tile (`+0x1c`, `+0x20`, its
    /// footprint's low corner) explored.
    pub(crate) fn gatherable_spent(&self, searcher: &Unit, candidate: &Unit) -> bool {
        assert!(searcher.alive, "one just trained");
        assert!(searcher.id != candidate.id, "never itself");
        self.gatherable_kind(searcher, candidate)
            && self.explored(searcher.owner, self.anchor(candidate))
    }

    /// What `CanGatherTarget` asks beside the amount left and the explored tile.
    fn gatherable_kind(&self, searcher: &Unit, candidate: &Unit) -> bool {
        if self.class_of(searcher).carry_capacity <= 0.0 {
            return false;
        }
        let typed = (2..=6).contains(&self.resource_type_of(candidate));
        let suits = match self.class_of(searcher).unit_class {
            crate::units::CITIZEN_CLASS => self.citizen_may_gather(searcher, candidate),
            crate::units::FISHING_BOAT_CLASS => self.boat_may_gather(searcher, candidate),
            _ => false,
        };
        let gatherable = typed && suits;
        assert!(!gatherable || suits);
        assert!(!gatherable || typed);
        gatherable
    }

    /// `CanGatherTarget`'s rule for a citizen (unit class 6): a Farm only its owner's, finished
    /// and at exactly its full hit points; anything else not on deep water (the tile class 1 of
    /// `+0x14`, its footprint's low corner: so a Dock, of a food type, may be a citizen's or not)
    /// and no citizen or fishing boat, and either another player's whom its owner is at war with
    /// (the world is everyone's enemy) or already dead: so a herd or body of an ally's, or a live
    /// one of its owner's, is left alone.
    fn citizen_may_gather(&self, searcher: &Unit, candidate: &Unit) -> bool {
        assert!(self.class_of(searcher).carry_capacity > 0.0, "a gatherer");
        if candidate.class == crate::units::FARM {
            let full = self.kind(candidate.owner, candidate.class).hit_points;
            return candidate.owner == searcher.owner
                && !candidate.foundation
                && candidate.hit_points == full;
        }
        let (x, y) = self.anchor(candidate);
        let deep =
            self.map().tile(x, y).is_some_and(|t| t.class == crate::map::TILE_CLASS_DEEP_WATER);
        let gatherer = [crate::units::CITIZEN_CLASS, crate::units::FISHING_BOAT_CLASS]
            .contains(&self.class_of(candidate).unit_class);
        let hostile = self.gathers_from(searcher.owner, candidate.owner);
        let may = !deep && !gatherer && (hostile || candidate.hit_points == 0);
        assert!(!may || !gatherer, "no gatherer is gathered");
        may
    }

    /// `CanGatherTarget`'s rule for a fishing boat (unit class 22): only the boats' resources
    /// (unit class 4, the fish), of a player its owner is at war with, as it is with the world.
    fn boat_may_gather(&self, searcher: &Unit, candidate: &Unit) -> bool {
        let fish = self.class_of(candidate).unit_class == crate::units::BOAT_RESOURCE_CLASS;
        let may = fish && self.gathers_from(searcher.owner, candidate.owner);
        assert!(!may || candidate.owner != searcher.owner, "never its own");
        assert!(!may || fish, "only fish");
        may
    }

    /// Whether `player` may take from `owner`'s live resources: another player, at war with it.
    fn gathers_from(&self, player: u8, owner: u8) -> bool {
        let takes = player != owner && self.at_war(player, owner);
        assert!(!takes || player != owner, "another player");
        assert!(usize::from(owner) < crate::world::PLAYER_COUNT_MAX, "a player slot");
        takes
    }

    /// The candidate's score from the centre (truncated squared distance): between tiles for
    /// a simple unit, from the centre's middle to the position for a complex one; a dead
    /// forest animal scores 0.
    fn score(&self, candidate: &Unit, center: &Unit, simple: bool) -> i64 {
        let class = self.class_of(candidate);
        if class.family == ANIMAL_FAMILY && !candidate.alive {
            return 0;
        }
        let distance = if simple {
            let (cx, cy) = candidate.tile();
            let (ox, oy) = self.anchor(center);
            let (dx, dy) = (i64::from(cx) - i64::from(ox), i64::from(cy) - i64::from(oy));
            #[allow(clippy::cast_precision_loss, reason = "tiles of a map under 1024")]
            let squared = (dx * dx + dy * dy) as f32;
            squared
        } else {
            let ((x, y), size) = self.footprint(center);
            #[allow(clippy::cast_precision_loss, reason = "tiles of a map under 1024")]
            let middle = (x as f32 + size as f32 * 0.5, y as f32 + size as f32 * 0.5);
            squared_to((candidate.x, candidate.y), middle)
        };
        assert!(distance.is_finite() && distance >= 0.0);
        #[allow(clippy::cast_possible_truncation, reason = "a distance on the map")]
        let score = i64::from(distance as i32);
        assert!(score >= 0);
        score
    }

    /// What a land search adds to a candidate's score for lying in another region
    /// (`FindNearestResource` 005ff2e9..005ff366): 400 when the region of the searcher's tile
    /// (`GetRegionId_005f84d8`, 0 where none lies) differs from that of the tile `point`, the
    /// approach point, floors to. A dead forest animal scores 0 whatever its region, the
    /// override coming after the penalty.
    pub(crate) fn region_penalty(
        &self,
        searcher: &Unit,
        candidate: &Unit,
        point: (f32, f32),
    ) -> i64 {
        let class = self.class_of(candidate);
        if class.family == ANIMAL_FAMILY && !candidate.alive {
            return 0;
        }
        let (x, y) = searcher.tile();
        let tile = (i32::try_from(x).expect("a tile"), i32::try_from(y).expect("a tile"));
        let own = self.region_at(tile).unwrap_or(0);
        let beside = (super::approach::floor(point.0), super::approach::floor(point.1));
        let theirs = self.region_at(beside).unwrap_or(0);
        let penalty = if own == theirs { 0 } else { REGION_PENALTY };
        assert!(penalty == 0 || own != theirs, "only another region costs");
        assert!(point.0.is_finite() && point.1.is_finite(), "an approach point");
        penalty
    }

    /// `FindNearestResource` (005fef27): the ring search. Each ring around the centre's
    /// footprint (sides, then all four corners) is shuffled with `random_shuffle` (one draw
    /// per tile after the first, off the map included) and walked in order; the lowest score
    /// below `2 · rings²` wins, the earlier on ties, and a score of 0 ends the search after its
    /// ring.
    pub(crate) fn find_nearest_resource(&mut self, searcher: u32, search: Search) -> Option<u32> {
        self.find_nearest_resource_excluding(searcher, search, &[])
    }

    /// [`World::find_nearest_resource`] skipping the resources whose ids are in `excluded`
    /// (the search's list argument, which `FindResourceNearDropSite_0060c634` fills with the
    /// resources it found full).
    pub(crate) fn find_nearest_resource_excluding(
        &mut self,
        searcher: u32,
        search: Search,
        excluded: &[u32],
    ) -> Option<u32> {
        assert!((0..=RINGS_MAX).contains(&search.rings), "rings are clamped");
        if !search.again {
            self.passes.begin();
        }
        let (mut corner, mut size) =
            self.footprint(&self.units()[crate::map::index(search.center)]);
        let extent = size;
        let passes = self.passes;
        for passed in excluded {
            // A resource passed over wins nothing, as one with no free tile beside it.
            if let Some(slot) = self.index_of(*passed) {
                passes.keep(slot, Beside::Full);
            }
        }
        // The draws below change no unit, so what a candidate is asked of itself is asked once,
        // here, and a ring asks only whether a tile beside it is free. The nearest rings' come
        // first, twice as many each time: most searches end among them.
        let by_distance = self.scores_by_distance(search.kind);
        let mut read = if by_distance { NEAR_RINGS.min(search.rings) } else { search.rings };
        let mut found = self.candidates(searcher, (search, read), &passes.candidates);
        let limit = 2 * i64::from(search.rings) * i64::from(search.rings);
        let mut best: Option<(u32, i64)> = None;
        let mut ring = Ring::new();
        for distance in 1..=search.rings {
            if best.is_some_and(|(_, score)| score == 0) {
                break;
            }
            // Only a score below the best's wins, and the region penalty only adds to it. Where
            // the score is the distance, every resource first reached by this ring or a farther
            // one scores at least the square of the rings before it.
            let bar = best.map_or(limit, |(_, score)| score);
            let least = i64::from(distance - 1) * i64::from(distance - 1);
            if by_distance && bar <= least {
                self.pass_rings(size, search.rings - distance + 1);
                break;
            }
            if distance > read {
                read = (2 * read).min(search.rings);
                found = self.candidates(searcher, (search, read), &passes.candidates);
            }
            self.ring(corner, size, false, &mut ring);
            let length = crate::map::index(ring.count);
            assert_eq!(ring.count, ring.sides + 4, "every corner, without the wall test");
            assert_eq!(size, 2 * distance - 2 + extent, "a ring wider each time");
            for i in 1..length {
                let j = crate::map::index(self.random_below(u32::try_from(i + 1).expect("small")));
                ring.tiles.swap(i, j);
            }
            let mut covered = Covered([0; 32]);
            let mut count = 0usize;
            for (at, candidate) in (0u16..).zip(&passes.candidates[..found]) {
                let candidate = candidate.get();
                let reaches =
                    (i32::from(candidate.near)..=i32::from(candidate.far)).contains(&distance);
                if reaches && candidate.score < bar {
                    passes.on_ring[count].set(at);
                    count += 1;
                    covered.mark(&candidate);
                }
            }
            // A ring no candidate reaches still draws its shuffle, but has nothing to score.
            if count > 0 {
                let (all, on) = (&passes.candidates[..found], &passes.on_ring[..count]);
                for &tile in ring.tiles[..length].iter().filter(|t| covered.may_hold(**t)) {
                    self.score_tile(searcher, (tile, limit), (all, on), &mut best);
                }
            }
            (corner, size) = ((corner.0 - 1, corner.1 - 1), size + 2);
        }
        assert!(best.is_none_or(|(_, score)| score < limit), "only scores below the limit");
        assert!(best.is_none_or(|(index, _)| index != search.center), "never the centre");
        best.map(|(index, _)| self.units()[crate::map::index(index)].id)
    }

    /// The shuffles of `rings` rings whose order nobody reads, the first round a square of `size`
    /// tiles a side: one draw for each of a ring's tiles after its first.
    fn pass_rings(&mut self, size: i32, rings: i32) {
        assert!(size >= 1, "round a footprint");
        assert!((0..=RINGS_MAX).contains(&rings), "rings are clamped");
        for ring in 0..rings {
            let tiles = 4 * (size + 2 * ring) + 4;
            for _ in 1..tiles {
                self.random_passed();
            }
        }
    }

    /// The resources `searcher` may take whose footprint lies within the search's square: of the
    /// kind looked for, gatherable and in its zone. The square is of `rings` rings, at most the
    /// search's.
    fn candidates(
        &self,
        searcher: u32,
        (search, rings): (Search, i32),
        out: &[Cell<Candidate>; CANDIDATES_MAX],
    ) -> usize {
        /// A footprint of at most 16 tiles stands this near its unit's position.
        const FOOTPRINT_REACH: i32 = 9;
        let unit = &self.units()[crate::map::index(searcher)];
        let center = &self.units()[crate::map::index(search.center)];
        let model = search.model.map(|m| &self.units()[crate::map::index(m)]);
        let land = self.class_of(unit).unit_class != crate::units::FISHING_BOAT_CLASS;
        let ((x, y), size) = self.footprint(center);
        let (low_x, low_y) = (x - rings, y - rings);
        let (high_x, high_y) = (x + size + rings, y + size + rings);
        #[allow(clippy::cast_precision_loss, reason = "tiles of a map under 1024")]
        let square = (
            ((low_x - FOOTPRINT_REACH) as f32, (low_y - FOOTPRINT_REACH) as f32),
            ((high_x + FOOTPRINT_REACH) as f32, (high_y + FOOTPRINT_REACH) as f32),
        );
        let mut count = 0usize;
        self.each_near(square, &mut |index, found| {
            if index == search.center || found.held || found.amount == 0 {
                return;
            }
            let class = self.class_of(found);
            let kind = self.resource_type_of(found);
            if !(2..=6).contains(&kind) {
                return;
            }
            let (corner, extent) = self.footprint(found);
            let outside = corner.0 + extent <= low_x
                || corner.1 + extent <= low_y
                || corner.0 >= high_x
                || corner.1 >= high_y;
            if outside {
                return;
            }
            let kind_ok = if land {
                self.matches_kind(found, model, search.kind, search.animals)
            } else {
                (search.kind == 1 || kind == search.kind)
                    && class.unit_class == crate::units::BOAT_RESOURCE_CLASS
                    && (search.animals || class.family != ANIMAL_FAMILY)
            };
            if !kind_ok
                || !self.gatherable(unit, found)
                || !self.tile_in_unit_zone(unit, self.anchor(found))
            {
                return;
            }
            let simple = class.unit_class == 1 && found.class != 0xdf;
            let score = if land {
                self.score(found, center, simple)
            } else {
                // Boats: no dead-animal rule.
                self.score(&Unit { alive: true, ..*found }, center, simple)
            };
            let (near, far) = reach(((x, y), size), (corner, extent));
            assert!(near <= rings + extent + size, "inside the search square");
            let small = |value: i32| i16::try_from(value).expect("a tile of the map");
            let corner = (small(corner.0), small(corner.1));
            let (size, near, far) = (small(extent), small(near), small(far));
            crate::room::place("resources in reach", count, CANDIDATES_MAX);
            out[count].set(Candidate { index, score, corner, size, near, far });
            count += 1;
        });
        assert!(count <= CANDIDATES_MAX);
        assert!(out[..count].iter().all(|c| c.get().index != search.center));
        count
    }

    /// Whether what a search of resource type `kind` finds scores by its distance alone: not
    /// where a dead forest animal, which scores 0 wherever it lies, may be among it.
    fn scores_by_distance(&self, kind: i32) -> bool {
        let animal = |class: &crate::classes::Class| {
            [ANIMAL_FAMILY, FISH_FAMILY].contains(&class.family) && class.resource_type == kind
        };
        let only = (3..=6).contains(&kind) && !self.rules.classes.iter().any(animal);
        assert!(!only || kind != 2, "food may be an animal");
        assert!(self.rules.classes.len() < 1 << 16, "a bounded table");
        only
    }

    /// Scores every candidate covering `tile` (`FindNearestResource`'s object walk), a score
    /// below `limit` and the best's winning.
    fn score_tile(
        &mut self,
        searcher: u32,
        (tile, limit): ((i32, i32), i64),
        (all, on): (&[Cell<Candidate>], &[Cell<u16>]),
        best: &mut Option<(u32, i64)>,
    ) {
        if self.map_tile(tile).is_none() {
            return;
        }
        // The tile's list, newest first (`notes/world.md` 3.3.1): the covering candidates by
        // descending listing stamp, picked one at a time below the last.
        let covers = |candidate: &Candidate| {
            let (x, y) = (i32::from(candidate.corner.0), i32::from(candidate.corner.1));
            let size = i32::from(candidate.size);
            (x..x + size).contains(&tile.0) && (y..y + size).contains(&tile.1)
        };
        let mut last: Option<(u32, u32)> = None;
        for _ in 0..=on.len() {
            let key = |candidate: &Candidate| {
                (self.units()[crate::map::index(candidate.index)].listed, candidate.index)
            };
            let next = on
                .iter()
                .map(|at| all[usize::from(at.get())].get())
                .filter(|c| covers(c) && last.is_none_or(|l| key(c) < l))
                .max_by_key(|c| key(c));
            let Some(candidate) = next else { break };
            last = Some(key(&candidate));
            let bar = best.map_or(limit, |(_, s)| s);
            if candidate.score >= bar {
                continue;
            }
            let penalty = match self.beside(searcher, candidate.index) {
                Beside::Full => continue,
                Beside::Near => 0,
                Beside::Apart => REGION_PENALTY,
            };
            if candidate.score + penalty < bar {
                *best = Some((candidate.index, candidate.score + penalty));
            }
        }
        assert!(best.is_none_or(|(_, s)| s < limit));
        assert!(searcher < self.unit_count);
    }

    /// What resource `slot` has free beside it for `searcher`, asked once a pass
    /// (`super::passes`): the region penalty a land search adds, or none for a boat.
    fn beside(&mut self, searcher: u32, slot: u32) -> Beside {
        if let Some(known) = self.passes.known(slot) {
            return known;
        }
        let unit = &self.units()[crate::map::index(searcher)];
        let found = &self.units()[crate::map::index(slot)];
        let land = self.class_of(unit).unit_class != crate::units::FISHING_BOAT_CLASS;
        let answer = match self.resource_approach(unit, found) {
            None => Beside::Full,
            Some(point) if land && self.region_penalty(unit, found, point) > 0 => Beside::Apart,
            Some(_) => Beside::Near,
        };
        self.passes.keep(slot, answer);
        assert!(land || answer != Beside::Apart, "boats pay no region penalty");
        assert!(searcher != slot, "a gatherer is no resource");
        answer
    }

    /// FindNewResource's search for citizen `index` (`FUN_005ff50c`, from `EnterFindNewResource`
    /// 0060fcb8): like its gather goal's resource (of its type, else of the load's), first
    /// around that resource, then around the citizen; rings `round(LOS × 5)`.
    pub(crate) fn find_new_resource(&mut self, index: u32) -> Option<u32> {
        self.find_new_resource_excluding(index, None)
    }

    /// [`World::find_new_resource`] passing over `passed`, a resource with no standing point, and,
    /// with the `pass` its list's searches share, every one passed over before it in that list
    /// (which `EEUGGather::GetDestination` 0060f76d fills). Those keep the answer their own search gave
    /// them, that no tile beside them is free: the searches of one list share one pass, for
    /// nothing moves between them, and a Farm's gatherer, whose free tiles depend on the Farm,
    /// is never among them.
    pub(crate) fn find_new_resource_after(
        &mut self,
        index: u32,
        (passed, pass): (u32, Option<u32>),
    ) -> Option<u32> {
        let slot = self.index_of(passed).expect("a resource just tried");
        assert!(pass.is_none_or(|p| p == self.passes.at_hand()), "no search but the list's");
        let found = self.find_new_resource_excluding(index, Some((passed, pass.is_some())));
        assert!(pass.is_none_or(|p| p == self.passes.at_hand()), "one pass for the whole list");
        assert_eq!(self.passes.known(slot), Some(Beside::Full), "kept as passed over");
        found
    }

    /// [`World::find_new_resource_after`], or with nothing passed over.
    fn find_new_resource_excluding(
        &mut self,
        index: u32,
        passed: Option<(u32, bool)>,
    ) -> Option<u32> {
        let unit = self.units()[crate::map::index(index)];
        let model = match unit.goal.target {
            Target::Gather { resource: Some(id), .. } => self.index_of(id),
            _ => None,
        };
        let kind = model.map_or(i32::from(unit.load_type), |m| {
            self.resource_type_of(&self.units()[crate::map::index(m)])
        });
        let rings = crate::scalar::round_ties_even(self.class_of(&unit).line_of_sight * 5.0);
        let rings = rings.clamp(0, RINGS_MAX);
        let again = passed.is_some_and(|(_, again)| again);
        let excluded = passed.map(|(id, _)| id);
        let excluded = excluded.as_slice();
        let mut search = Search { center: index, model, kind, rings, animals: true, again };
        // The old resource centres the search only when the citizen stands in its zone
        // (`FindNewResource_005ff50c`, `IsTileInUnitZone_004256be`).
        let near =
            |m: &u32| self.tile_in_unit_zone(&self.units()[crate::map::index(*m)], unit.tile());
        if let Some(center) = model.filter(near) {
            search.center = center;
            if let Some(found) = self.find_nearest_resource_excluding(index, search, excluded) {
                return Some(found);
            }
            (search.center, search.again) = (index, true);
        }
        let found = self.find_nearest_resource_excluding(index, search, excluded);
        assert!(found != Some(unit.id), "a citizen is no resource");
        assert!(model.is_none_or(|m| m < self.unit_count), "a unit of the world");
        assert_eq!(search.center, index, "the second search is around the citizen");
        assert!((0..=RINGS_MAX).contains(&rings));
        found
    }

    /// WaitForOpenPosition's entry (`EEUGGather::EnterWaitForOpenPosition` 00611946): with no
    /// resource, Idle. At fish (object 315), another
    /// fish around it, if any, becomes the resource and the citizen goes to MoveToWaitingArea.
    /// Anything else: one draw for the idle animation (7 below one half or for a high
    /// shooter, else 8; the port's animations do not tell them apart), and resource mode ends.
    pub(crate) fn wait_for_position(&mut self, index: u32) -> Option<u16> {
        let unit = self.units()[crate::map::index(index)];
        let Target::Gather { resource: Some(id), storage, mode } = unit.goal.target else {
            return Some(super::action::IDLE);
        };
        let Some(at) = self.index_of(id) else { return Some(super::action::IDLE) };
        let resource = self.units()[crate::map::index(at)];
        // A computer player's farmer goes Idle here.
        if self.is_computer(unit.owner) && resource.class == crate::units::FARM {
            return Some(super::action::IDLE);
        }
        if resource.class == FISH {
            let rings = crate::scalar::round_ties_even(self.class_of(&unit).line_of_sight * 5.0);
            let kind = self.resource_type_of(&resource);
            let rings = rings.clamp(0, RINGS_MAX);
            let again = false;
            let search = Search { center: at, model: Some(at), kind, rings, animals: true, again };
            let found = self.find_nearest_resource(index, search).filter(|f| *f != id)?;
            self.turn_gather(index, Target::Gather { resource: Some(found), storage, mode });
            assert_ne!(found, id, "another fish");
            assert!(self.unit(found).is_some(), "a fish of the world");
            return Some(citizen::MOVE_TO_WAITING_AREA);
        }
        // It faces its resource, then the idle pair, one draw, not held
        // (`EnterWaitForOpenPosition` 00611946).
        if at != index {
            self.face_unit(index, at);
        }
        let which = self.idle_pick(index);
        self.start_animation(index, which, false);
        if mode == super::Mode::Resource {
            let target = Target::Gather { resource: Some(id), storage, mode: super::Mode::Storage };
            self.unit_mut(index).goal.target = target;
        }
        assert!(resource.id == id);
        assert!(
            self.units()[crate::map::index(index)].goal.target != unit.goal.target
                || mode != super::Mode::Resource
        );
        None
    }
}

/// The fish object, which waiting citizens leave for other fish.
pub(super) const FISH: u16 = 315;

/// The squared distance from `at` to `point` as `DistanceSquaredToPoint_005ffec0` returns it:
/// both differences, both squares and their sum on the stack, stored once by the caller
/// (`FindNearestResource` 005ff29c) before its floor, which `as` is for this non-negative
/// value.
pub(super) fn squared_to(at: (f32, f32), point: (f32, f32)) -> f32 {
    assert!(at.0.is_finite() && at.1.is_finite(), "a position");
    let (dx, dy) = (X87::load(at.0) - point.0, X87::load(at.1) - point.1);
    let squared = (dx * dx + dy * dy).store();
    assert!(squared >= 0.0, "a square");
    assert!(squared.is_finite(), "a distance on the map");
    squared
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::{Beside, REGION_PENALTY, Search};

    /// A forest of more trees than the search once had room for, all made before the nearest
    /// tree: the nearest is still found, as the tiles' own lists give it (005fef27).
    #[test]
    fn a_big_forest_hides_no_tree() {
        let mut fixture = crate::world::tests::Fixture::sized(32);
        fixture.make_room(2048);
        fixture.classes[2].unit_class = crate::units::CITIZEN_CLASS;
        fixture.classes[3].unit_class = 1;
        let mut world = fixture.world(1);
        world.set_war(1, 0, true);
        world.set_sees_all(1, true);
        // Every tile of the diamond's first 36 rows, up to 36 tiles either side of its middle.
        let mut trees = 0;
        for y in 0..36u8 {
            for x in 0..64u8 {
                if world.map.tile(u32::from(x), u32::from(y)).is_some() {
                    let at = (f32::from(x) + 0.5, f32::from(y) + 0.5);
                    world.spawn(0, 3, at.0, at.1, None).unwrap();
                    trees += 1;
                }
            }
        }
        assert!(trees > 1024, "more than the search once held: {trees}");
        let citizen = world.spawn(1, 2, 30.5, 40.5, None).unwrap();
        let near = world.spawn(0, 3, 32.5, 40.5, None).unwrap();
        let index = world.index_of(citizen).unwrap();
        let search =
            Search { center: index, model: None, kind: 3, rings: 32, animals: false, again: false };
        assert_eq!(world.find_nearest_resource(index, search), Some(near));
    }

    /// A gatherer passing over one tree after another finds the same ones, and leaves the
    /// generator the same, whether its searches share their answers and stop at the rings that
    /// matter, or each asks afresh and walks every ring (as it must where a resource of the kind
    /// may be a forest animal); the next gatherer, elsewhere, is not given the first's answers.
    #[test]
    fn searching_on_changes_no_choice() {
        let chains = [true, false].map(|again| {
            let mut fixture = crate::world::tests::Fixture::sized(32);
            fixture.make_room(2048);
            fixture.classes[2].unit_class = crate::units::CITIZEN_CLASS;
            fixture.classes[3].unit_class = 1;
            if !again {
                let class = fixture.classes.last_mut().expect("classes");
                (class.family, class.resource_type) = (super::ANIMAL_FAMILY, 3);
            }
            let mut world = fixture.world(1);
            assert_eq!(world.scores_by_distance(3), again, "only one may stop early");
            world.set_war(1, 0, true);
            world.set_sees_all(1, true);
            // A packed wood with a clearing a tile wide through it.
            for y in 0..36u8 {
                for x in (0..64u8).filter(|x| *x != 30) {
                    if world.map.tile(u32::from(x), u32::from(y)).is_some() {
                        world.spawn(0, 3, f32::from(x) + 0.5, f32::from(y) + 0.5, None).unwrap();
                    }
                }
            }
            let mut chosen = std::vec::Vec::new();
            for at in [(30.5, 40.5), (20.5, 37.5)] {
                let citizen = world.spawn(1, 2, at.0, at.1, None).unwrap();
                let index = world.index_of(citizen).unwrap();
                let mut passed = std::vec::Vec::new();
                for _ in 0..40 {
                    let search = Search {
                        center: index,
                        model: None,
                        kind: 3,
                        rings: 32,
                        animals: false,
                        again: again && !passed.is_empty(),
                    };
                    let found = world.find_nearest_resource_excluding(index, search, &passed);
                    let found = found.expect("trees are left");
                    // The nearest rings' trees decide as all of them would: none left scores
                    // less.
                    let count = world.candidates(index, (search, 32), &world.passes.candidates);
                    let (mut least, mut won) = (i64::MAX, i64::MAX);
                    for at in 0..count {
                        let candidate = world.passes.candidates[at].get();
                        let id = world.units()[crate::map::index(candidate.index)].id;
                        let score = match world.beside(index, candidate.index) {
                            _ if passed.contains(&id) => continue,
                            Beside::Full => continue,
                            Beside::Near => candidate.score,
                            Beside::Apart => candidate.score + REGION_PENALTY,
                        };
                        least = least.min(score);
                        if id == found {
                            won = score;
                        }
                    }
                    assert_eq!(won, least, "the least score of every tree");
                    passed.push(found);
                }
                chosen.extend(passed);
            }
            (chosen, world.random_state())
        });
        assert_eq!(chains[0], chains[1]);
        assert_eq!(chains[0].0.len(), 80, "forty each");
    }

    /// A gatherer passes over more trees than the port once had room to list, each found once, and
    /// the next is the one a search that is told them all finds.
    #[test]
    fn a_gatherer_passes_over_any_number_of_trees() {
        let mut fixture = crate::world::tests::Fixture::sized(64);
        fixture.make_room(4096);
        fixture.classes[2].unit_class = crate::units::CITIZEN_CLASS;
        fixture.classes[2].line_of_sight = 20.0;
        fixture.classes[3].unit_class = 1;
        let mut world = fixture.world(1);
        world.set_war(1, 0, true);
        world.set_sees_all(1, true);
        let citizen = world.spawn(1, 2, 63.5, 64.5, None).unwrap();
        for y in (32..96u8).step_by(2) {
            for x in (24..104u8).filter(|x| (*x, y) != (63, 64)) {
                if world.map.tile(u32::from(x), u32::from(y)).is_some() {
                    world.spawn(0, 3, f32::from(x) + 0.5, f32::from(y) + 0.5, None).unwrap();
                }
            }
        }
        let index = world.index_of(citizen).unwrap();
        world.unit_mut(index).load_type = 3;
        let mut found = world.find_new_resource(index);
        let (mut passed, mut pass) = (std::vec::Vec::new(), None);
        for _ in 0..1100 {
            let id = found.expect("trees are left");
            passed.push(id);
            found = world.find_new_resource_after(index, (id, pass));
            pass = Some(world.passes.at_hand());
        }
        let told = Search {
            center: index,
            model: None,
            kind: 3,
            rings: super::RINGS_MAX,
            animals: true,
            again: false,
        };
        assert!(found.is_some(), "one more");
        assert_eq!(world.find_nearest_resource_excluding(index, told, &passed), found);
        passed.sort_unstable();
        passed.dedup();
        assert_eq!(passed.len(), 1100, "each once");
    }

    /// Who may gather what (`CanGatherTarget` 00616255), one change at a time from a citizen
    /// beside a bear of the world's: an ally's live animal no, an enemy's yes, a dead one of
    /// either yes; not on deep water, not another citizen, and not the citizen's own Town Center's
    /// kind of unit class. A fishing boat takes only fish, and a soldier nothing.
    #[test]
    fn what_a_gatherer_may_gather() {
        use crate::units::{BOAT_RESOURCE_CLASS, CITIZEN_CLASS, FISHING_BOAT_CLASS};
        let mut fixture = crate::world::tests::Fixture::new();
        fixture.players = 3;
        fixture.classes[2].unit_class = CITIZEN_CLASS;
        fixture.classes[3].resource_type = 2;
        let mut world = fixture.world(7);
        world.set_war(1, 0, true);
        world.set_war(1, 2, false);
        let citizen = world.spawn(1, 2, 5.5, 5.5, None).unwrap();
        let animal = world.spawn(0, 3, 6.5, 5.5, None).unwrap();
        let citizen = *world.unit(citizen).unwrap();
        let wild = *world.unit(animal).unwrap();
        assert!(world.gatherable(&citizen, &wild), "the world's");
        let empty = super::Unit { amount: 0, ..wild };
        assert!(!world.gatherable(&citizen, &empty), "nothing left");
        let mut other = super::Unit { owner: 2, ..wild };
        assert!(!world.gatherable(&citizen, &other), "an ally's, alive");
        (other.hit_points, other.alive) = (0, false);
        assert!(world.gatherable(&citizen, &other), "an ally's, dead");
        other = super::Unit { owner: 2, ..wild };
        world.set_war(1, 2, true);
        assert!(world.gatherable(&citizen, &other), "an enemy's, alive");
        other.owner = 1;
        assert!(!world.gatherable(&citizen, &other), "its own, alive");
        world.stats_mut(1, 2).unit_class = FISHING_BOAT_CLASS;
        assert!(!world.gatherable(&citizen, &wild), "a boat takes no bear");
        world.stats_mut(0, 3).unit_class = BOAT_RESOURCE_CLASS;
        assert!(world.gatherable(&citizen, &wild), "but a fish");
        world.stats_mut(1, 2).unit_class = 5;
        assert!(!world.gatherable(&citizen, &wild), "a soldier gathers nothing");
        world.stats_mut(1, 2).unit_class = CITIZEN_CLASS;
        assert!(world.gatherable(&citizen, &wild), "a citizen may, from the shore");
        let (x, y) = wild.tile();
        assert!(world.map_mut().set_class(x, y, crate::map::TILE_CLASS_DEEP_WATER));
        assert!(!world.gatherable(&citizen, &wild), "not on deep water");
    }

    /// The squared distance is stored once from the stack: from (10.5, 10.5) to
    /// (16.630898, 27.89) it is just under 340, which the `f32` steps rounded up to 340;
    /// whole differences agree.
    #[test]
    #[allow(clippy::cast_possible_truncation, reason = "the floor of a distance")]
    fn squared_distances_round_once() {
        let at = (f32::from_bits(0x4185_0c14), f32::from_bits(0x41df_1eb8));
        let (dx, dy) = (at.0 - 10.5, at.1 - 10.5);
        assert_eq!(super::squared_to(at, (10.5, 10.5)) as i32, 339, "one store");
        assert_eq!((dx * dx + dy * dy) as i32, 340, "every step rounded");
        assert_eq!(super::squared_to((13.5, 14.5), (10.5, 10.5)), 25.0, "whole numbers agree");
    }
}
