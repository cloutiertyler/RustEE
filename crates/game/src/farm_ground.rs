//! The ground a Farm's mesh was made on, where the map's has changed since.
//!
//! The Farm's effect builds the ground of its mesh as it is made and the stalks at its first
//! update with the Farm finished (`crate::farm_mesh`), each from the heights of that moment.
//! Only the scenario editor's elevation brush has it build them again (`ElevationChanged`
//! 004e78ea, whose one caller is `EESEAPaintElevation::Execute` 00598165): a building that levels
//! the ground beside a Farm in play (`FlattenGroundUnderBuilding_0061d80b`, an Airport's runway
//! 0061f0de) moves the corners they share, and the Farm keeps the mesh it had. NeoEE, game 92077,
//! tick 4157: a shell meets a corner 0.43 tiles above the levelled ground.
//!
//! So the heights are kept here for the Farms such a change reached, and for no other: every
//! other Farm's mesh is that of the map as it is. An original's load builds the meshes afresh.
//!
//! **[port]** Kept for the Farm's own footprint of two tiles, past which a mesh follows the map,
//! and for [`FARMS_MAX`] Farms, past which the game stops.

use crate::scalar::X87;
use crate::units::{FARM, Unit};
use crate::world::World;

/// The footprint kept, in tiles a side: the game's one Farm's.
const TILES: u32 = 2;
/// Corners along a row, and rows: the footprint's, and the row before them, which the last line
/// of stalks may read by a rounding (its y is counted down from the next row's).
const COLUMNS: usize = TILES as usize + 1;
const ROWS: usize = TILES as usize + 2;
/// The most Farms with ground of their own.
pub(crate) const FARMS_MAX: usize = 1024;
/// Words of a saved entry: the Farm, whether its stalks are up, and the two grounds.
pub(crate) const WORDS: usize = 2 + 2 * COLUMNS * ROWS;

const _: () = assert!(COLUMNS == 3 && ROWS == 4 && WORDS == 26);

/// The heights of a footprint's corners, from the row before its low one.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Heights([f32; COLUMNS * ROWS]);

impl Heights {
    /// Corner `column` of row `row`, counted from the footprint's low corner.
    pub(crate) fn corner(&self, column: u32, row: u32) -> f32 {
        assert!(column <= TILES && row <= TILES, "a corner of the footprint");
        let height = self.0[crate::map::index(row + 1) * COLUMNS + crate::map::index(column)];
        assert!(height.is_finite(), "a height");
        height
    }

    /// The mesh's height on corner line `column` at `y`, over a footprint whose low row is `low`
    /// (`GetMeshZ`, as `Map::mesh_height` works it on a whole x).
    pub(crate) fn along(&self, column: u32, y: f32, low: u32) -> X87 {
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a row of the map, under 512"
        )]
        let row = y as u32;
        assert!(row + 1 >= low && row < low + TILES, "a line of stalks");
        let share = f64::from(y) - f64::from(row);
        let at = crate::map::index(row + 1 - low) * COLUMNS + crate::map::index(column);
        let (near, far) = (f64::from(self.0[at]), f64::from(self.0[at + COLUMNS]));
        assert!((0.0..1.0).contains(&share), "between two rows");
        X87::load_double(share * far + (1.0 - share) * near)
    }
}

/// A Farm whose mesh is not that of the map as it is: the ground it was made on, and the ground
/// its stalks were, `None` until they are up.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Kept {
    pub(crate) farm: u32,
    pub(crate) ground: Heights,
    pub(crate) stalks: Option<Heights>,
}

/// The Farms with ground of their own, in the order a change first reached them.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct FarmGrounds {
    kept: [Kept; FARMS_MAX],
    count: u32,
}

impl FarmGrounds {
    #[allow(clippy::large_stack_arrays, reason = "built once, in the caller's tables")]
    pub(crate) fn new() -> FarmGrounds {
        const { assert!(FARMS_MAX > 0) };
        FarmGrounds { kept: [Kept::default(); FARMS_MAX], count: 0 }
    }

    /// Forgets every Farm, in place.
    pub(crate) fn clear(&mut self) {
        self.retain(|_| false);
        assert!(self.all().is_empty(), "none kept");
    }

    pub(crate) fn all(&self) -> &[Kept] {
        assert!(crate::map::index(self.count) <= FARMS_MAX, "bounded");
        &self.kept[..crate::map::index(self.count)]
    }

    /// What is kept for Farm `farm`.
    pub(crate) fn of(&self, farm: u32) -> Option<&Kept> {
        assert!(crate::map::index(self.count) <= FARMS_MAX, "a short list");
        self.all().iter().find(|kept| kept.farm == farm)
    }

    /// Adds `kept`. The game stops when the list is full: a shot over a Farm left out would meet
    /// other ground than the original's.
    fn push(&mut self, kept: Kept) {
        assert!(self.of(kept.farm).is_none(), "one entry a Farm");
        let held = crate::map::index(self.count);
        let at = crate::room::place("Farms with ground of their own", held, FARMS_MAX);
        self.kept[at] = kept;
        self.count += 1;
        assert!(self.count > 0, "held");
    }

    /// Leaves only the entries `keep` answers yes to, in their order.
    fn retain(&mut self, mut keep: impl FnMut(&Kept) -> bool) {
        let before = self.count;
        let mut left = 0usize;
        for at in 0..crate::map::index(before) {
            if keep(&self.kept[at]) {
                self.kept[left] = self.kept[at];
                left += 1;
            }
        }
        self.kept[left..].fill(Kept::default());
        self.count = u32::try_from(left).expect("bounded");
        assert!(self.count <= before, "only fewer");
    }

    /// The words a save keeps of `kept`.
    pub(crate) fn words(kept: &Kept) -> [u32; WORDS] {
        assert!(kept.ground.0.iter().all(|h| h.is_finite()), "heights");
        let mut words = [0u32; WORDS];
        (words[0], words[1]) = (kept.farm, u32::from(kept.stalks.is_some()));
        let stalks = kept.stalks.unwrap_or_default();
        let heights = kept.ground.0.iter().chain(&stalks.0);
        for (word, height) in words[2..].iter_mut().zip(heights) {
            *word = height.to_bits();
        }
        assert!(words[1] <= 1, "a flag");
        words
    }

    /// Whether `words` are an entry's as a save writes them.
    pub(crate) fn sound(words: &[u32; WORDS]) -> bool {
        let heights = words[2..].iter().all(|word| f32::from_bits(*word).is_finite());
        assert!(words.len() == 2 + 2 * COLUMNS * ROWS, "two grounds");
        heights && words[1] <= 1
    }

    /// Takes an entry a save kept; false for words no save writes.
    pub(crate) fn restore(&mut self, words: &[u32; WORDS]) -> bool {
        let mut grounds = [Heights::default(); 2];
        for (at, word) in words[2..].iter().enumerate() {
            grounds[at / (COLUMNS * ROWS)].0[at % (COLUMNS * ROWS)] = f32::from_bits(*word);
        }
        let full = crate::map::index(self.count) == FARMS_MAX;
        if full || !FarmGrounds::sound(words) || self.of(words[0]).is_some() {
            return false;
        }
        let [ground, stalks] = grounds;
        let kept = Kept { farm: words[0], ground, stalks: (words[1] == 1).then_some(stalks) };
        assert!(kept.stalks.is_some() == (words[1] == 1), "as it was kept");
        self.push(kept);
        true
    }
}

/// The low corner of `farm`'s footprint, for a Farm of the size kept.
fn low_corner(world: &World<'_>, farm: &Unit) -> Option<(u32, u32)> {
    let size = world.class_of(farm).tile_size;
    if farm.class != FARM || size != TILES || !farm.alive || farm.held {
        return None;
    }
    let low = farm.corner(size);
    assert!(farm.x >= 0.0 && farm.y >= 0.0, "on the map");
    assert!(low.0 < world.map().side(), "on the grid");
    Some(low)
}

impl World<'_> {
    /// The heights under the footprint whose low corner is `low`, as they are.
    fn heights_under(&self, low: (u32, u32)) -> Option<Heights> {
        let mut heights = Heights::default();
        for (at, height) in heights.0.iter_mut().enumerate() {
            let (column, row) = (at % COLUMNS, at / COLUMNS);
            let x = low.0 + u32::try_from(column).expect("small");
            let y = (low.1 + u32::try_from(row).expect("small")).checked_sub(1)?;
            *height = self.map().vertex_height(x, y)?;
        }
        assert!(heights.0.iter().all(|h| h.is_finite()), "heights of the map");
        Some(heights)
    }

    /// The corners from `low` to `high` are about to change: every Farm with one of them keeps
    /// the ground its mesh was made on, unless it keeps one already.
    pub(crate) fn keep_farm_grounds(&mut self, low: (i32, i32), high: (i32, i32)) {
        assert!(low.0 <= high.0 && low.1 <= high.1, "a rectangle");
        let whole = |v: u32| i32::try_from(v).expect("a tile under 512");
        let reach = whole(TILES);
        let mut at = 0;
        // Each slot once: the walk goes up.
        while let Some(index) = self.marked_from(crate::rosters::Mark::Farm, at) {
            at = index + 1;
            let farm = self.units()[crate::map::index(index)];
            let Some(corner) = low_corner(self, &farm) else { continue };
            let (x, y) = (whole(corner.0), whole(corner.1));
            let across = x <= high.0 && low.0 <= x + reach;
            if !across || y > high.1 || low.1 > y + reach || self.farm_grounds.of(farm.id).is_some()
            {
                continue;
            }
            let Some(ground) = self.heights_under(corner) else { continue };
            // The update that puts the stalks up is the first to move them.
            let up = !farm.foundation && farm.stalks != crate::farm_mesh::Sway::default();
            let kept = Kept { farm: farm.id, ground, stalks: up.then_some(ground) };
            self.farm_grounds.push(kept);
        }
        assert!(at <= self.unit_count, "every slot walked");
    }

    /// Drops what is kept for Farms that are gone, and for those whose ground is the map's.
    pub(crate) fn settle_farm_grounds(&mut self) {
        let before = self.farm_grounds.count;
        let mut stays = [false; FARMS_MAX];
        for (stay, kept) in stays.iter_mut().zip(self.farm_grounds.all()) {
            let farm = self.unit(kept.farm).copied();
            let low = farm.and_then(|farm| low_corner(self, &farm));
            let present = low.and_then(|low| self.heights_under(low));
            *stay = present.is_some_and(|now| {
                kept.ground != now || kept.stalks.is_some_and(|stalks| stalks != now)
            });
        }
        let mut at = 0usize;
        self.farm_grounds.retain(|_| {
            at += 1;
            stays[at - 1]
        });
        assert!(self.farm_grounds.count <= before, "only fewer");
        let mut kept = self.farm_grounds.all().iter();
        assert!(kept.all(|kept| self.unit(kept.farm).is_some()), "Farms there are");
    }

    /// Farm `index`'s stalks go up on the ground as it is (004e7761, 004e5ce1).
    pub(crate) fn raise_stalks(&mut self, index: u32) {
        let farm = self.units()[crate::map::index(index)];
        assert!(!farm.foundation, "a finished Farm");
        let Some(at) = self.farm_grounds.all().iter().position(|kept| kept.farm == farm.id) else {
            return;
        };
        let now = low_corner(self, &farm).and_then(|low| self.heights_under(low));
        self.farm_grounds.kept[at].stalks = now;
        assert!(self.farm_grounds.kept[at].farm == farm.id, "its own");
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use crate::farm_mesh::Stalks;
    use crate::world::tests::Fixture;

    const STALKS: Stalks = Stalks { height: 0.3, rows: 3, swing: 0.05, milliseconds: 100.0 };

    fn fields() -> Fixture {
        let mut fixture = Fixture::new();
        while fixture.classes.len() <= usize::from(FARM) {
            fixture.classes.push(fixture.classes[1]);
        }
        fixture.classes[usize::from(FARM)].tile_size = TILES;
        fixture
    }

    /// The height, in tiles over the map's datum, of the ground's corner (`column`, `row`) and
    /// of the stalks' first foot on the last line, in Farm `id`'s mesh.
    fn drawn(world: &World<'_>, id: u32) -> (f32, f32) {
        let farm = *world.unit(id).unwrap();
        let mesh = world.farm_mesh(&farm).unwrap();
        let ground = mesh.model();
        let stalks = ground.child(0);
        let foot = if stalks.vertices > 3 { stalks.vertex(0, 33).position[2] } else { 0.0 };
        (ground.vertex(0, 6).position[2] * 2.0, foot * 2.0)
    }

    /// Game 92077: a corner of a Farm's low edge stood high as it was laid, and a building
    /// levelled the ground beside it. A Farm finished before that keeps its ground and its
    /// stalks; one finished after has the old ground under stalks on the new. A change out of
    /// reach keeps nothing, and neither does one that leaves the heights as they were.
    #[test]
    fn a_farm_keeps_the_ground_it_was_laid_on() {
        for finished in [true, false] {
            let mut fixture = fields();
            let mut world = fixture.world(3);
            let mut table = crate::models::Table::new(&[], &[], &[]);
            table.stalks = Some(STALKS);
            world.models = Some(table);
            let id = world.spawn(0, FARM, 6.0, 6.0, None).unwrap();
            let index = world.index_of(id).unwrap();
            assert!(world.map.restore_height(5 * 13 + 5, 0.5), "the low corner");
            world.unit_mut(index).foundation = !finished;
            world.sway_farms();
            world.keep_farm_grounds((8, 5), (9, 9));
            assert!(world.farm_grounds.all().is_empty(), "past its corners");
            world.keep_farm_grounds((3, 3), (5, 5));
            assert_eq!(world.farm_grounds.all().len(), 1, "a corner shared");
            world.settle_farm_grounds();
            assert!(world.farm_grounds.all().is_empty(), "nothing changed");
            world.keep_farm_grounds((3, 3), (5, 5));
            assert!(world.map.restore_height(5 * 13 + 5, 0.0));
            world.settle_farm_grounds();
            world.unit_mut(index).foundation = false;
            world.sway_farms();
            let (ground, foot) = drawn(&world, id);
            assert!((ground - 0.501).abs() < 1.0e-5, "the ground it was laid on: {ground}");
            let grown = if finished { 0.501 } else { 0.001 };
            assert!((foot - grown).abs() < 1.0e-4, "finished {finished}: {foot}");
            let words = FarmGrounds::words(&world.farm_grounds.all()[0]);
            let mut again = FarmGrounds::new();
            assert!(again.restore(&words), "as a save has it");
            assert_eq!(again, *world.farm_grounds);
            assert!(!again.restore(&words), "one entry a Farm");
            world.unit_mut(index).alive = false;
            world.settle_farm_grounds();
            assert!(world.farm_grounds.all().is_empty(), "it is gone");
            world.unit_mut(index).alive = true;
        }
    }

    /// Kept heights give the stalks' feet the very bits the map gives them.
    #[test]
    fn kept_heights_are_read_as_the_maps() {
        let mut fixture = fields();
        let mut world = fixture.world(3);
        for at in 0..13 * 13u32 {
            let height = f32::from(u8::try_from(at * 37 % 101).unwrap()) * 0.013;
            assert!(world.map.restore_height(at, height));
        }
        let kept = world.heights_under((5, 5)).unwrap();
        for column in 0..=TILES {
            for y in [5.0f32, 5.333_333_5, 5.666_666_5, 6.0, 6.333_333, 6.999_999_5, 4.999_999_5] {
                #[allow(clippy::cast_precision_loss, reason = "a tile")]
                let map = world.map.mesh_height((5 + column) as f32, y).unwrap();
                assert_eq!(kept.along(column, y, 5).double().to_bits(), map.double().to_bits());
            }
            assert_eq!(Some(kept.corner(column, 2)), world.map.vertex_height(5 + column, 7));
        }
    }

    /// One Farm more than the list holds stops the game, and a save of more is no save.
    #[test]
    #[should_panic(expected = "the Farms with ground of their own are full: 1024, 1024 fit")]
    fn a_farm_past_the_room_stops_the_game() {
        let mut grounds = std::boxed::Box::new(FarmGrounds::new());
        for farm in 0..1024 {
            grounds.push(Kept { farm, ..Kept::default() });
        }
        let words = FarmGrounds::words(&Kept { farm: 1024, ..Kept::default() });
        assert!(!grounds.restore(&words), "a save has no more");
        grounds.push(Kept { farm: 1024, ..Kept::default() });
    }
}
