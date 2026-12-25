//! The forests (`EEAIForest`, `notes/movement.md` 2.1.3): the continent manager's records of the
//! forest path areas, which keep their tiles from the map analysis until the trees on them are
//! used up, and the regrowth timer that each tree gathered from them asks.
//!
//! **Built** with the path areas (`FUN_004240d3`, `EEWorld::SetUpGame` through `FUN_00427d42`):
//! the scan runs `x` from the last column down and, in each, `y` from the last row down; a tile
//! of an area with no path area yet seeds a flood of its classification
//! (`EEAIAStarPathAreaGoal::AcceptTile_0041b9c9`). A land tile with a tree on it
//! (`FUN_0042ca21`: an object of resource kind 3 in its list) is forest, kind 4, whose flood
//! takes every diagonal (the machine's corner flag cleared) over the forest tiles of the same
//! area. `CreatePathArea_0041b470` makes an `EEAIForest` for each with the next forest id (the
//! goal's `+0x8e`, from 1), its area (`+0x80`), its tiles (`+0x1c` counts them) and its tree
//! kinds; `FUN_004240d3` then lists each forest on its continent (`FUN_0042c361`). So the
//! forests are numbered in the order the scan first meets them, and they never share a tile.
//!
//! **Kept** (`FUN_004285c6`, from `EEPlayer::OnUnitKilled` 0055c397 for a tree in play, flag
//! `DAT_00918e97`): when a tree is used up (`FUN_0061724d` at 0, which calls the player's slot
//! 0xc4, `OnUnitKilled`, and empties its wood word first), the forest holding its tile
//! (`FindLinkedAreaAtUnit_0042c4d5`) loses that tile unless another tree with wood stands on
//! it, the positive signed bytes (`+0x14`) of the tile and its eight neighbours fall by ten (not
//! below 0), and a forest left with no tile is taken off its continent and freed. Nothing adds a
//! tile: the sector upkeep cuts sub-sectors again (`crate::subsectors`) but leaves the forests.
//!
//! **Asked**: the forest holding a tile (`FindLinkedAreaContainingPoint_00425cc3`, through the
//! tile's continent's list; `GetLinkedAreaIdAtPoint_006129b1` its id), and on every gather
//! action at a tree (`EEUGGather::GatherOnce` 00611801), its regrowth
//! (`TreeGatherRegrowth_00617841`): when the forest holding the tree's tile has more than one
//! tile and its time (`+0x7c`, 0 when made) has come, a citizen or fishing boat draws a margin
//! `U(0, 2)` and a count `U(1, 2)` (3 and 3 for any other gatherer, without draws), and
//! `SpawnAmbientObjectsNearTile_0042c935` places that many objects: while the tree's tile is
//! still the forest's, each tries up to eleven points in the tile's square grown by the margin
//! (its low sides held at 0), `y` then `x` drawn, until one is the forest's, else the tree's
//! tile; then the time becomes `now + U(125000, 275000)` ms.
//!
//! Like the other map analysis records these are derived: neither saved nor hashed, and built
//! afresh after a load as `EEWorld::SetUpGame` builds them (`crate::subsectors`).

use crate::world::World;

/// Forest records a world holds, ids `1..FORESTS_MAX` past which the game
/// stops.
pub const FORESTS_MAX: usize = 4096;
/// A tree's resource type (`class+0x568`), wood.
const WOOD: i32 = 3;
/// The gatherers whose regrowth draws its margin and count: citizens and fishing boats
/// (`class+0x4b4` 6 and 0x16).
const DRAWING_GATHERERS: [i32; 2] = [6, 22];
/// The regrowth wait, `U(125000, 275000)` ms (`0x1e848`, `0x43238`).
const REGROWTH_MILLISECONDS: (u32, u32) = (125_000, 275_000);
/// The eagle a tree's gathering startles (`dbobjects` 327, "Res - Eagle", unit class 28).
pub const EAGLE: u16 = 327;
/// The points one placement tries (`0042c935`: a count from 10 down while not below 0).
const PLACEMENT_TRIES: u32 = 11;
/// The eight neighbours a forest floods to: its corner rule is off, so every diagonal joins.
const NEIGHBOURS: [(i32, i32); 8] =
    [(0, -1), (-1, 0), (1, 0), (0, 1), (-1, -1), (1, -1), (1, 1), (-1, 1)];

const _: () = assert!(FORESTS_MAX <= u16::MAX as usize + 1, "ids are 16 bits");
const _: () = assert!(REGROWTH_MILLISECONDS.0 < REGROWTH_MILLISECONDS.1);

/// One forest (`EEAIForest`, 0x84 bytes): its area (`+0x80`), its tiles (the point set's count,
/// `+0x1c`) and its regrowth time (`+0x7c`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Forest {
    pub area: u16,
    pub tiles: u32,
    pub regrow_at: u32,
    /// The box its tiles were made in, `(x_min, y_min, x_max, y_max)` (port-only: the point set
    /// is the map's labels, and as tiles only leave, the box still holds every one).
    pub bounds: [u16; 4],
    /// Its trees of the three kinds when it was made (`+0x6c` to `+0x74`, [`tree_kind`]). The
    /// original takes a tile's off as it leaves (`RemovePoint` 0042cb4b), but only their first
    /// reading, the forest's kind, is ever used, so here they stay **[port]**.
    kinds: [u32; 3],
    live: bool,
}

impl World<'_> {
    /// `FUN_0042ca21`: on a tile other than deep water, the kind ([`tree_kind`]) of the first
    /// object on its list (newest first, `crate::contacts`) whose class's type (`+0x568`) is
    /// wood; 0 when there is none.
    pub(crate) fn tile_tree_kind(&self, tile: (u32, u32)) -> u8 {
        let deep = self.map.tile(tile.0, tile.1).is_none_or(|t| t.class == 1);
        if deep {
            return 0;
        }
        let wood = &mut |at: u32| {
            let unit = &self.units[crate::map::index(at)];
            self.kind(unit.owner, unit.class).resource_type == WOOD
        };
        let tree = self.newest_listed_on(tile, wood);
        let kind = tree.map_or(0, |at| tree_kind(self.units[crate::map::index(at)].class));
        assert!(kind <= 3, "a tree's kind or none");
        assert!(tree.is_some() || kind == 0, "no tree, no kind");
        kind
    }
}

/// The kind of a tree by its class (`FUN_0042ca4f`): 1 for the jungle's objects, 3 for the
/// desert's, 2 for any other.
fn tree_kind(class: u16) -> u8 {
    let kind = match class {
        0xee | 0xef | 0x151..=0x158 => 1,
        0x159 | 0x15a | 0x15e..=0x161 => 3,
        _ => 2,
    };
    assert!((1..=3).contains(&kind), "one of three");
    assert!(kind != 2 || !(0x151..=0x15a).contains(&class), "those have a kind of their own");
    kind
}

impl Forest {
    /// The highest kind it had a tree of when it was made (`+0x68`, `UpdateResourceKind`
    /// 0042ca9d: it walks its map of the three counts in order and takes each kind whose count
    /// is above 0, not above the last one's), which the ambient sounds' census asks (0051a5d5).
    pub fn kind(&self) -> u8 {
        let last = (1u8..=3).rev().find(|k| self.kinds[usize::from(*k) - 1] > 0).unwrap_or(2);
        assert!((1..=3).contains(&last), "one of three");
        assert!(self.kinds.iter().skip(usize::from(last)).all(|k| *k == 0), "none higher");
        last
    }

    pub fn live(&self) -> bool {
        assert!(self.live || self.tiles == 0, "a freed forest has no tiles");
        self.live
    }
}

/// The forests by id (the continent manager's table `+0x70`) and the last id given.
#[derive(Debug, PartialEq, Eq)]
pub struct Forests {
    records: [Forest; FORESTS_MAX],
    count: u16,
}

impl Forests {
    /// One more record than it holds, for `crate::world::fields`' tests.
    #[cfg(test)]
    pub(crate) fn mark_one(&mut self) {
        self.make(1);
    }

    /// What decides later play (`crate::world::fields`): the records up to the last one given,
    /// free ones among them, which the next takes in turn.
    pub(crate) fn decides(&self) -> impl core::fmt::Debug + PartialEq + '_ {
        let Forests { records, count } = self;
        let used = &records[..=usize::from(*count)];
        assert!(used.len() <= records.len(), "ids of the table");
        assert!(!used[0].live, "id 0 is none");
        used
    }

    #[allow(clippy::large_stack_arrays, reason = "built once, as part of the world")]
    pub const EMPTY: Forests = Forests {
        records: [Forest {
            area: 0,
            tiles: 0,
            regrow_at: 0,
            bounds: [0; 4],
            kinds: [0; 3],
            live: false,
        }; FORESTS_MAX],
        count: 0,
    };

    /// The live forest `id`.
    pub fn get(&self, id: u16) -> Option<&Forest> {
        let found = self.records.get(usize::from(id)).filter(|f| id != 0 && f.live);
        assert!(found.is_none_or(|f| f.tiles > 0), "a live forest has tiles");
        found
    }

    /// The highest id given since the last build.
    pub fn count(&self) -> u16 {
        assert!(usize::from(self.count) < FORESTS_MAX, "ids stay under the bound");
        self.count
    }

    fn clear(&mut self) {
        let used = usize::from(self.count) + 1;
        self.records[..used].fill(Forest::default());
        self.count = 0;
        assert!(self.records.iter().all(|f| !f.live), "cleared");
    }

    /// A new forest of `area` with no tiles yet. The game stops past the bound.
    fn make(&mut self, area: u16) -> u16 {
        assert!(area != 0, "a forest lies in an area");
        crate::room::place("forests", usize::from(self.count), FORESTS_MAX - 1);
        self.count += 1;
        let id = self.count;
        let bounds = [u16::MAX, u16::MAX, 0, 0];
        self.records[usize::from(id)] = Forest { area, bounds, live: true, ..Forest::default() };
        assert!(self.records[usize::from(id)].live);
        id
    }
}

impl World<'_> {
    /// The forests (`crate::forest_areas`).
    pub fn forests(&self) -> &Forests {
        assert!(self.forests.count() == 0 || self.graph.built, "built with the sub-sectors");
        self.forests
    }

    /// The forest holding tile `(x, y)` (`FindLinkedAreaContainingPoint_00425cc3`;
    /// `GetLinkedAreaIdAtPoint_006129b1` gives its id), `None` when there is none.
    pub fn forest_at(&self, (x, y): (u32, u32)) -> Option<u16> {
        let id = self.map.forest(x, y);
        if id == 0 {
            return None;
        }
        let forest = self.forests.get(id).expect("a labelled tile's forest stands");
        assert_eq!(forest.area, self.map.area(x, y), "in its own area");
        Some(id)
    }

    /// Makes the forests from the classification `crate::subsectors` wrote into the path
    /// storage's `parent` grid (kind 4 in the low four bits, the area above): the scan and
    /// floods of `FUN_004240d3` (see the module's notes). The storage's `cost` grid holds each
    /// flood's queue.
    pub(crate) fn build_forests(&mut self, forest_kind: u8) {
        let side = self.map.side();
        self.forests.clear();
        self.map.clear_forests();
        let at = |x: u32, y: u32| crate::map::index(y * side + x);
        for x in (0..side).rev() {
            for y in (0..side).rev() {
                let code = self.path.parent[at(x, y)];
                let seeds = code != 0 && code & 0xf == u32::from(forest_kind);
                if !seeds || self.map.forest(x, y) != 0 {
                    continue;
                }
                let area = u16::try_from(code >> 4 & 0x3ff).expect("ten bits");
                let id = self.forests.make(area);
                let tiles = self.flood_forest((x, y), code, id);
                self.forests.records[usize::from(id)].tiles = tiles;
            }
        }
        // Each forest tile counts once, by the kind of the first tree on its list (the flood's
        // `AcceptTile_0041b9c9` asks `FUN_0042ca21` of every tile it takes).
        for x in 0..side {
            for y in 0..side {
                let id = self.map.forest(x, y);
                let kind = self.tile_tree_kind((x, y));
                if id != 0 && kind != 0 {
                    self.forests.records[usize::from(id)].kinds[usize::from(kind) - 1] += 1;
                }
            }
        }
        assert!(usize::from(self.forests.count) < FORESTS_MAX);
        assert!(self.forests.get(0).is_none(), "ids start at 1");
    }

    /// Labels the tiles of `code` joined to `seed` by sides and corners with forest `id`;
    /// returns how many.
    fn flood_forest(&mut self, seed: (u32, u32), code: u32, id: u16) -> u32 {
        let side = self.map.side();
        let cells = side * side;
        self.map.set_forest(seed.0, seed.1, id);
        self.path.cost[0] = seed.1 * side + seed.0;
        let mut bounds = [u16::MAX, u16::MAX, 0, 0];
        let (mut head, mut tail) = (0u32, 1u32);
        for _ in 0..cells {
            if head == tail {
                break;
            }
            let k = self.path.cost[crate::map::index(head)];
            head += 1;
            let (x, y) = (k % side, k / side);
            let (bx, by) = (u16::try_from(x).expect("a tile"), u16::try_from(y).expect("a tile"));
            bounds = [bounds[0].min(bx), bounds[1].min(by), bounds[2].max(bx), bounds[3].max(by)];
            for (dx, dy) in NEIGHBOURS {
                let (Some(nx), Some(ny)) = (x.checked_add_signed(dx), y.checked_add_signed(dy))
                else {
                    continue;
                };
                let cell = ny * side + nx;
                if nx >= side || ny >= side || self.path.parent[crate::map::index(cell)] != code {
                    continue;
                }
                if self.map.forest(nx, ny) == 0 {
                    self.map.set_forest(nx, ny, id);
                    self.path.cost[crate::map::index(tail)] = cell;
                    tail += 1;
                }
            }
        }
        assert_eq!(head, tail, "the map bounds the flood");
        assert!(tail >= 1 && tail <= cells, "the seed and at most every tile");
        assert!(bounds[0] <= bounds[2] && bounds[1] <= bounds[3], "the seed at least");
        self.forests.records[usize::from(id)].bounds = bounds;
        tail
    }

    /// A tree killed outright, as a scenario's effect kills one: `EEPlayer::OnUnitKilled`
    /// (0055c397) empties its wood word and, as for one used up, takes its tile out of its
    /// forest. Any other unit is left alone.
    pub(crate) fn killed_tree_gone(&mut self, index: u32) {
        let unit = self.units[crate::map::index(index)];
        let class = self.class_of(&unit);
        if class.resource_type != WOOD || class.unit_class != 1 || !class.blocks {
            return;
        }
        assert!(!unit.alive, "killed");
        self.units[crate::map::index(index)].amount = 0;
        self.tree_used_up(index);
        assert_eq!(self.units[crate::map::index(index)].amount, 0, "its wood gone");
    }

    /// A tree used up (`FUN_004285c6`, see the module's notes): unit `index`, whose wood word
    /// is already 0.
    pub(crate) fn tree_used_up(&mut self, index: u32) {
        let tree = self.units[crate::map::index(index)];
        assert_eq!(tree.amount, 0, "used up");
        assert_eq!(self.class_of(&tree).resource_type, WOOD, "a tree");
        let (x, y) = tree.tile();
        let Some(id) = self.forest_at((x, y)) else {
            return;
        };
        if self.tree_with_wood_on((x, y)) {
            return;
        }
        self.map.set_forest(x, y, 0);
        let forest = &mut self.forests.records[usize::from(id)];
        forest.tiles -= 1;
        let emptied = forest.tiles == 0;
        // The tile's and its neighbours' positive bytes fall by ten (`+0x14`, the land's count
        // of the trees around it, and the water's distance from the shore alike).
        for (dx, dy) in NEIGHBOURS.iter().chain(&[(0, 0)]) {
            let (Some(nx), Some(ny)) = (x.checked_add_signed(*dx), y.checked_add_signed(*dy))
            else {
                continue;
            };
            let value = self.map.value(nx, ny);
            if value > 0 {
                self.map.set_value(nx, ny, (value - 10).max(0));
            }
        }
        if emptied {
            self.forests.records[usize::from(id)] = Forest::default();
        }
        assert!(self.map.forest(x, y) == 0, "the tile left its forest");
    }

    /// Whether a tree with wood left stands on tile `(x, y)`, listed there by its footprint.
    pub(crate) fn tree_with_wood_on(&self, (x, y): (u32, u32)) -> bool {
        #[allow(clippy::cast_precision_loss, reason = "tiles under 512 are exact")]
        let centre = (x as f32 + 0.5, y as f32 + 0.5);
        let mut found = false;
        self.each_near(crate::lookup::around(centre, 1.0), &mut |_, unit| {
            if unit.held || unit.deleted || unit.amount == 0 {
                return;
            }
            if self.class_of(unit).resource_type != WOOD {
                return;
            }
            let ((cx, cy), size) = self.footprint(unit);
            let (tx, ty) = (i64::from(x), i64::from(y));
            let (cx, cy, size) = (i64::from(cx), i64::from(cy), i64::from(size));
            found = found || ((cx..cx + size).contains(&tx) && (cy..cy + size).contains(&ty));
        });
        assert!(x < self.map.side() && y < self.map.side(), "on the map");
        found
    }

    /// A gather action at tree `tree` by `gatherer` (`TreeGatherRegrowth_00617841`, see the
    /// module's notes).
    pub(crate) fn tree_gathered(&mut self, tree: u32, gatherer: u32) {
        let resource = self.units[crate::map::index(tree)];
        assert_eq!(self.class_of(&resource).resource_type, WOOD, "a tree");
        let tile = resource.tile();
        let Some(id) = self.forest_at(tile) else {
            return;
        };
        let now = self.now_milliseconds();
        let forest = self.forests.records[usize::from(id)];
        if forest.regrow_at > now || forest.tiles <= 1 {
            return;
        }
        let gatherer = self.units[crate::map::index(gatherer)];
        let (margin, count) = if DRAWING_GATHERERS.contains(&self.class_of(&gatherer).unit_class) {
            let margin = self.random_integer(0, 2);
            (margin, self.random_integer(1, 2))
        } else {
            (3, 3)
        };
        let _ = self.place_around_tree(id, tile, margin, count);
        let wait = self.random_integer(REGROWTH_MILLISECONDS.0, REGROWTH_MILLISECONDS.1);
        self.forests.records[usize::from(id)].regrow_at = wait + now;
        assert!(wait >= REGROWTH_MILLISECONDS.0);
    }

    /// `SpawnAmbientObjectsNearTile_0042c935` for forest `id`: while `tile` is still the
    /// forest's, `count` eagles round it. Each tries up to eleven points of the tile's square
    /// grown by `margin` (`y` then `x` drawn), takes the first of the forest, else the tile, and
    /// is made there for the world's player through the eagle class's slot 12
    /// (`CreateUnitAtTile`, `DAT_00941dbc` = `DAT_009418a0[327]`, the class table by object
    /// id), which takes the next serial and the factory's draws before the next eagle's points;
    /// then its `+0x344` is raised ([`crate::units::Unit::startled`]), so the herd that takes it
    /// leaves the map. An eagle the world cannot make still takes its serial, as the runway
    /// pieces do. Returns the eagles made.
    fn place_around_tree(&mut self, id: u16, (x, y): (u32, u32), margin: u32, count: u32) -> u32 {
        if self.map.forest(x, y) != id {
            return 0;
        }
        let (x_low, y_low) = (x.saturating_sub(margin), y.saturating_sub(margin));
        let (x_high, y_high) = (x + margin, y + margin);
        let mut made = 0u32;
        for _ in 0..count {
            let mut spot = None;
            for _ in 0..PLACEMENT_TRIES {
                let drawn_y = self.random_integer(y_low, y_high);
                let drawn_x = self.random_integer(x_low, x_high);
                if self.map.forest(drawn_x, drawn_y) == id {
                    spot = Some((drawn_x, drawn_y));
                    break;
                }
            }
            let (spot_x, spot_y) = spot.unwrap_or((x, y));
            let half = self
                .rules
                .classes
                .get(usize::from(EAGLE))
                .map_or(0.5, |c| c.tile_size.clamp(1, 16) as f32 * 0.5);
            let center = (spot_x as f32 + half, spot_y as f32 + half);
            match self.spawn_as(0, EAGLE, Some(center), None, (None, true, true, true)) {
                Ok(eagle) => {
                    let index = self.index_of(eagle).expect("just made");
                    self.unit_mut(index).startled = true;
                    made += 1;
                }
                Err(_) => self.reserve_serials(0, 1),
            }
        }
        assert!(count >= 1, "at least one");
        assert!(margin <= 3, "the margins drawn or given");
        made
    }
}

#[cfg(test)]
pub(crate) mod tests {
    #![allow(clippy::cast_possible_truncation, reason = "test counts and seeds are small")]
    extern crate std;

    use std::vec::Vec;

    use rts_engine::random::Random;

    use crate::world::World;
    use crate::world::tests::Fixture;

    /// A 16-tile world whose class 3 is a tree (wood, unit class 1, blocking).
    pub(crate) fn woods(fixture: &mut Fixture) -> World<'_> {
        *fixture = Fixture::sized(16);
        fixture.classes[3].unit_class = 1;
        fixture.classes[3].resource_type = super::WOOD;
        fixture.classes[3].blocks = true;
        fixture.classes[3].resource_amount = 5;
        fixture.classes[2].unit_class = 6;
        fixture.world(1)
    }

    pub(crate) fn plant(world: &mut World<'_>, tiles: &[(u32, u32)]) -> Vec<u32> {
        #[allow(clippy::cast_precision_loss, reason = "small tiles")]
        let ids = tiles
            .iter()
            .map(|(x, y)| world.spawn(0, 3, *x as f32 + 0.5, *y as f32 + 0.5, None).unwrap())
            .collect();
        world.build_sub_sectors();
        ids
    }

    /// `FUN_004240d3`'s scan meets the forests from the last column down, each column from
    /// the last row down, so the eastern pair (19, 15)-(20, 16), joined by a corner, is forest
    /// 1 and the western one (14, 14) forest 2; a tile with no tree has none.
    #[test]
    fn forests_are_numbered_in_the_scan_order_and_joined_by_corners() {
        let mut fixture = Fixture::new();
        let mut world = woods(&mut fixture);
        plant(&mut world, &[(14, 14), (19, 15), (20, 16)]);
        assert_eq!(world.forest_at((20, 16)), Some(1));
        assert_eq!(world.forest_at((19, 15)), Some(1), "a corner joins");
        assert_eq!(world.forest_at((14, 14)), Some(2));
        assert_eq!(world.forest_at((16, 16)), None);
        assert_eq!(world.forests().get(1).unwrap().tiles, 2);
        assert_eq!(world.forests().get(2).unwrap().tiles, 1);
        assert_eq!(world.forests().get(1).unwrap().kind(), 2, "plain trees");
    }

    /// `FUN_0042ca4f`'s kinds and `UpdateResourceKind` (0042ca9d): the highest kind with a
    /// tree, however many the others have.
    #[test]
    fn a_forest_is_of_the_highest_kind_it_has_a_tree_of() {
        let kinds = [0xee, 0xf0, 0x150, 0x151, 0x158, 0x159, 0x15b, 0x15e, 0x161, 0x162];
        assert_eq!(kinds.map(super::tree_kind), [1, 2, 2, 1, 1, 3, 2, 3, 3, 2]);
        let of = |kinds| super::Forest { kinds, ..super::Forest::default() }.kind();
        assert_eq!([of([2, 0, 0]), of([5, 1, 0]), of([9, 3, 1])], [1, 2, 3]);
    }

    /// `FUN_004285c6`: a used-up tree takes its tile out of its forest and lowers the
    /// positive bytes round it by ten; the forest's last tile frees it. A tile keeps its
    /// forest while the forest is not re-flooded, so a middle tile gone leaves one forest.
    #[test]
    fn a_used_up_tree_leaves_its_forest_and_the_last_frees_it() {
        let mut fixture = Fixture::new();
        let mut world = woods(&mut fixture);
        let trees = plant(&mut world, &[(15, 16), (16, 16), (17, 16)]);
        world.map.set_value(16, 17, 15);
        world.map.set_value(14, 14, 15);
        let middle = world.index_of(trees[1]).unwrap();
        world.unit_mut(middle).amount = 0;
        world.tree_used_up(middle);
        assert_eq!(world.forest_at((16, 16)), None);
        assert_eq!(world.forest_at((15, 16)), Some(1), "still one forest");
        assert_eq!(world.forest_at((17, 16)), Some(1));
        assert_eq!(world.forests().get(1).unwrap().tiles, 2);
        assert_eq!(world.map.value(16, 17), 5, "a neighbour's byte falls by ten");
        assert_eq!(world.map.value(14, 14), 15, "two tiles off, not");
        for tree in [trees[0], trees[2]] {
            let index = world.index_of(tree).unwrap();
            world.unit_mut(index).amount = 0;
            world.tree_used_up(index);
        }
        assert!(world.forests().get(1).is_none(), "freed");
    }

    /// `TreeGatherRegrowth_00617841`: a citizen gathering from a forest of more than one tile
    /// draws the margin and the count, the placement's points and the next time; until then
    /// nothing is drawn, and a lone tree's forest draws nothing.
    #[test]
    fn a_tree_gathered_draws_its_forests_regrowth_once_due() {
        let mut fixture = Fixture::new();
        let mut world = woods(&mut fixture);
        let trees = plant(&mut world, &[(15, 16), (16, 16), (20, 20)]);
        let citizen = world.spawn(1, 2, 17.5, 18.5, None).unwrap();
        let (tree, lone) = (world.index_of(trees[0]).unwrap(), world.index_of(trees[2]).unwrap());
        let gatherer = world.index_of(citizen).unwrap();
        let before = world.random_state();
        world.tree_gathered(lone, gatherer);
        assert_eq!(world.random_state(), before, "a lone tree draws nothing");
        world.tree_gathered(tree, gatherer);
        assert_ne!(world.random_state(), before, "drawn");
        let at = world.forests().get(world.forest_at((15, 16)).unwrap()).unwrap().regrow_at;
        assert!((125_000..=275_000).contains(&at), "now + U(125000, 275000)");
        let after = world.random_state();
        world.tree_gathered(tree, gatherer);
        assert_eq!(world.random_state(), after, "not yet due");
    }

    /// Seeded woods of up to 30 trees on 12 by 12 tiles, built and then cut down in a random
    /// order: a tile is a forest's exactly when a tree stands on it; the ids run 1 to the count
    /// in the order the scan (last column down, last row down) first meets them; two trees a
    /// side or corner apart share a forest, and a forest's tile count is its labelled tiles;
    /// and with every tree used up no forest is left and no tile labelled.
    #[test]
    fn woods_are_forests_by_their_trees_and_are_freed_by_cutting() {
        for seed in 0..8u64 {
            let mut rng = crate::seeded::Seeded::new(seed + 100);
            let mut fixture = Fixture::new();
            let mut world = woods(&mut fixture);
            let mut tiles = Vec::new();
            for _ in 0..30 {
                let tile = (12 + rng.below(12), 12 + rng.below(12));
                if !tiles.contains(&tile) {
                    tiles.push(tile);
                }
            }
            let trees = plant(&mut world, &tiles);
            let side = world.map().side();
            let mut order = Vec::new();
            for x in (0..side).rev() {
                for y in (0..side).rev() {
                    let found = world.forest_at((x, y));
                    assert_eq!(found.is_some(), tiles.contains(&(x, y)), "seed {seed}: ({x}, {y})");
                    if let Some(id) = found.filter(|id| !order.contains(id)) {
                        order.push(id);
                    }
                }
            }
            let count = world.forests().count();
            assert_eq!(order, (1..=count).collect::<Vec<_>>(), "seed {seed}: scan order");
            for id in 1..=count {
                let labelled = tiles.iter().filter(|t| world.forest_at(**t) == Some(id)).count();
                assert_eq!(world.forests().get(id).unwrap().tiles as usize, labelled, "{seed}");
            }
            for &(x, y) in &tiles {
                for (dx, dy) in [(1i32, 0i32), (0, 1), (1, 1), (1, -1)] {
                    let next = (x.wrapping_add_signed(dx), y.wrapping_add_signed(dy));
                    if tiles.contains(&next) {
                        let (a, b) = (world.forest_at((x, y)), world.forest_at(next));
                        assert_eq!(a, b, "seed {seed}: ({x}, {y}) and {next:?} touch");
                    }
                }
            }
            let mut left = trees.clone();
            while !left.is_empty() {
                let tree = left.swap_remove(rng.below(left.len() as u32) as usize);
                let index = world.index_of(tree).unwrap();
                world.unit_mut(index).amount = 0;
                world.tree_used_up(index);
            }
            for id in 1..=count {
                assert!(world.forests().get(id).is_none(), "seed {seed}: forest {id} freed");
            }
            for &(x, y) in &tiles {
                assert_eq!(world.forest_at((x, y)), None, "seed {seed}: ({x}, {y}) cleared");
            }
        }
    }

    /// A tree used up where another tree with wood still stands keeps the forest's tile; with
    /// the other emptied too, the tile goes. (Two trees on one tile list together.)
    #[test]
    fn a_tile_stays_in_its_forest_while_another_tree_has_wood() {
        let mut fixture = Fixture::new();
        let mut world = woods(&mut fixture);
        let first = world.spawn(0, 3, 16.3, 16.3, None).unwrap();
        let second = world.spawn(0, 3, 16.7, 16.7, None).unwrap();
        world.build_sub_sectors();
        let (a, b) = (world.index_of(first).unwrap(), world.index_of(second).unwrap());
        assert_eq!(world.unit(first).unwrap().tile(), world.unit(second).unwrap().tile());
        assert_eq!(world.forest_at((16, 16)), Some(1));
        world.unit_mut(a).amount = 0;
        world.tree_used_up(a);
        assert_eq!(world.forest_at((16, 16)), Some(1), "wood still stands on it");
        world.unit_mut(b).amount = 0;
        world.tree_used_up(b);
        assert_eq!(world.forest_at((16, 16)), None);
    }

    /// A citizen's gathering from a forest of several tiles startles eagles
    /// (`SpawnAmbientObjectsNearTile_0042c935`, read from its disassembly 0042c935..0042ca1e):
    /// the margin and the count, then for each eagle its tries (`y` then `x`) until a point of
    /// the forest, the eagle made there for the world's player with the next serial and its bob
    /// phase drawn (`EEComplexUnit::Reset`) with Idle's two draws, and raised `+0x344`; last the next time. The herd
    /// the eagles then form leaves the map (`FUN_0049c882`: state 10), and its state sends the
    /// members off (`FUN_0049f83d`), drawing an edge area and a point of it.
    #[test]
    fn a_tree_gathered_startles_eagles_whose_herd_leaves_the_map() {
        let mut fixture = Fixture::new();
        let _ = woods(&mut fixture);
        let mut eagle = fixture.classes[1];
        eagle.unit_class = 28;
        eagle.family = 0x12;
        eagle.blocks = false;
        let filler = fixture.classes[1];
        fixture.classes.resize(usize::from(super::EAGLE), filler);
        fixture.classes.push(eagle);
        let mut storage = std::vec![crate::herds::Herd::EMPTY; crate::herds::HERDS_MAX];
        let records = [crate::herds::Animal {
            index: 0,
            object: 327,
            size_minimum: 4,
            size_maximum: 4,
            roam_minimum: 2,
            roam_maximum: 2,
            wander_minimum: 1000,
            wander_maximum: 2000,
            join_distance: 20,
            ..crate::herds::Animal::default()
        }];
        let mut world = fixture.world(1);
        world.set_animals(&records, &mut storage);
        let trees = plant(&mut world, &[(15, 16), (16, 16), (17, 16), (16, 17)]);
        let citizen = world.spawn(1, 2, 18.5, 18.5, None).unwrap();
        let tree = world.index_of(trees[1]).unwrap();
        let gatherer = world.index_of(citizen).unwrap();
        let forest = world.forest_at((16, 16)).unwrap();
        let serial = world.units().iter().filter(|u| u.owner == 0).map(|u| u.id).max().unwrap() + 1;
        let mut expected = Random::with_state(world.random_state());
        let margin = expected.integer_stored(0, 2);
        let count = expected.integer_stored(1, 2);
        let mut spots = Vec::new();
        for _ in 0..count {
            let low = |v: i32| (v - margin).max(0);
            let mut spot = (16, 16);
            for _ in 0..super::PLACEMENT_TRIES {
                let y = expected.integer_stored(low(16), 16 + margin);
                let x = expected.integer_stored(low(16), 16 + margin);
                if world.forest_at((x as u32, y as u32)) == Some(forest) {
                    spot = (x, y);
                    break;
                }
            }
            let _bob = expected.generate();
            let _idle = (expected.generate(), expected.generate());
            spots.push(spot);
        }
        let wait = expected.integer_stored(125_000, 275_000);
        world.tree_gathered(tree, gatherer);
        assert_eq!(world.random_state(), expected.state(), "every draw in order");
        let eagles: Vec<_> =
            world.units().iter().filter(|u| u.class == super::EAGLE).copied().collect();
        assert_eq!(eagles.len(), count as usize, "one eagle for each of the count");
        for (n, (eagle, spot)) in eagles.iter().zip(&spots).enumerate() {
            assert_eq!(eagle.owner, 0, "the world's");
            assert_eq!(
                eagle.id,
                serial + u32::try_from(n).unwrap(),
                "the next serials, in the order made"
            );
            assert!(eagle.startled, "+0x344 raised");
            assert_eq!(eagle.tile(), (spot.0 as u32, spot.1 as u32), "on the point found");
        }
        let regrow = world.forests().get(forest).unwrap().regrow_at;
        assert_eq!(regrow, wait as u32 + world.now_milliseconds());
        world.assign_herds(0);
        let herds = world.herds().all();
        assert_eq!(herds.len(), 1, "the eagles flock");
        assert_eq!(herds[0].mode, crate::herd_leaving::LEAVING, "a startled member: leaving");
        let before = world.random_state();
        assert_eq!(world.herd_leaves_map(0), 1000, "next due a second later");
        assert_ne!(world.random_state(), before, "an edge area and its point drawn");
        assert_eq!(world.herds().all()[0].mode, crate::herd_leaving::LEAVING, "still on the map");
        // Once every member is off the map the herd is in state 11, and the next upkeep kills
        // its units from the back with no body (`KillHerdUnits` 00557535); the last one gone
        // takes the herd away.
        world.herds.herds[0].mode = crate::herds::KILLED;
        world.update_herds();
        for eagle in &eagles {
            let index = world.index_of(eagle.id).unwrap();
            let dead = world.units()[crate::map::index(index)];
            assert!(!dead.alive && dead.corpse == 0, "killed with no body");
        }
        assert!(world.herds().all().is_empty(), "the herd is gone");
    }

    /// A tree struck to no hit points is only felled (`EEUnit::TakeDamage` 006172bc kills no
    /// object of unit class 0 or 1), so its sectors wait; its wood running out
    /// (`FUN_0061724d` → `EEPlayer::OnUnitKilled` 0055c397 → `FUN_004288a7(tree, 1)`) queues
    /// them for the next tick and takes its tile out of its forest (`FUN_004285c6`).
    #[test]
    fn a_felled_tree_queues_its_sectors_only_when_its_wood_runs_out() {
        let mut fixture = Fixture::new();
        let mut world = woods(&mut fixture);
        let trees = plant(&mut world, &[(15, 16), (16, 16), (17, 16)]);
        let tree = world.index_of(trees[1]).unwrap();
        assert!(!world.graph.upkeep, "nothing queued after the build");
        world.unit_mut(tree).hit_points = 0;
        world.fell(tree);
        assert!(!world.units()[tree as usize].alive, "felled");
        assert!(!world.graph.upkeep, "felling queues nothing");
        assert_eq!(world.forest_at((16, 16)), Some(1), "still the forest's");
        world.unit_mut(tree).amount = 0;
        world.resource_used_up(tree);
        assert!(world.graph.upkeep, "its sectors queued");
        assert_eq!(world.graph.upkeep_at, world.now_milliseconds() + 1, "for the next tick");
        assert_eq!(world.forest_at((16, 16)), None, "out of its forest");
    }

    /// A used-up tree leaves its tile's object list at the end of its tick (00559db2), before
    /// the cut it asked for, so the cut makes its tile land of the ground beside it, walkable
    /// land group and all; a tree only felled, wood left, keeps its tile forest (`FUN_0042ca21`
    /// asks the list for a tree, not for its wood). Citizens cutting into a wood stood idle
    /// before the tiles they had cleared, which stayed forest for good.
    #[test]
    fn a_used_up_trees_tile_is_land_at_the_next_cut() {
        let mut fixture = Fixture::new();
        let mut world = woods(&mut fixture);
        let trees = plant(&mut world, &[(15, 16), (16, 16), (17, 16)]);
        let [felled, used_up] = [trees[2], trees[0]].map(|t| world.index_of(t).unwrap());
        let land = world.path_area_at((14, 16));
        let groups = world.path_area_groups((14, 16));
        assert_ne!(groups.1, 0, "the ground beside the wood is walkable land");
        assert_ne!(world.path_area_at((15, 16)), land, "the wood is no part of it");
        world.unit_mut(felled).hit_points = 0;
        world.fell(felled);
        world.unit_mut(used_up).amount = 0;
        world.resource_used_up(used_up);
        world.delete_queued();
        let sectors = [(15, 16), (17, 16)].map(|t| world.graph.sector_of(t));
        sectors.iter().for_each(|s| world.recut(*s));
        assert_eq!(world.path_area_at((15, 16)), land, "land again");
        assert_eq!(world.path_area_groups((15, 16)), groups, "of the same group");
        assert_ne!(world.path_area_at((16, 16)), land, "a standing tree's tile is forest");
        assert_ne!(world.path_area_at((17, 16)), land, "and a felled one's with wood left");
    }
}
