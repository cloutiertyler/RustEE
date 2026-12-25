//! A Farm as a shot meets it: the mesh its effect builds and gives its physical model.
//!
//! The Farm's effect (`EEE3DFarm`, kind 0x29), made with the Farm even when it is laid as a site
//! (the class's creation effect, `CreateUnitAtTile` 0061ed60), makes at every update its own mesh
//! the model of the unit's body, at the class's footprint for a scale (`EEE3DFarm::Update`
//! 004e76be → `SetModel` 005f010d). So a shell or an arrow is tested (`crate::struck`) against
//! the ground under the crops and, once the Farm is finished, against the stalks, 0.3 tiles
//! high, not against the plate of the class's graphic.
//!
//! - **The ground** (`BuildGroundMesh` 004e4f4a), the root model: a vertex at each corner of
//!   each tile of the footprint, `n` tiles a side, in units of the footprint about its middle.
//!   Its height is the corner's less that of the corner at the footprint's low x and **last** row
//!   of tiles, plus 0.001 (`DAT_0082b7e4`). The body stands at the Farm's own height all the
//!   same, so on a slope the mesh lies above or below the ground it was made from.
//! - **The stalks** (`BuildStalksMesh` 004e5ce1), its one child: for each row of tiles from the
//!   last to the first, `rows` lines at `y + 1 − k/rows`, each an upright card a tile. They are
//!   built when the Farm is finished (`+0x340`, 004e7761); until then the child holds only the
//!   triangle its making left at the footprint's middle ([`UNBUILT`], `CreateMeshes` 004e6bcd).
//! - **The wind** (004e76be; the circle, 004e68aa): the share of a step under way grows by the
//!   tick's milliseconds over the record's; past 1 it loses 1 and the cards' tops move to the next
//!   place of 64 round a small circle, the odd columns' going round the other way. Until the
//!   first step they stand straight up.
//!
//! The effects are updated after the units (`EEEffectManager::Update_004fc94e`,
//! `notes/parity.md` 5.2), so a shot meets a Farm as the tick before left it.
//!
//! An original's save holds none of the swing (004e7664 writes the footprint and two flags), and a
//! load starts it afresh with the stalks upright (`RepairPointers` 004e75a1), for the Farms its
//! file lists an effect of (`crate::farm_effects`).
//!
//! The mesh is written as a model file into a buffer (`model`'s current layout) for the engine's
//! own test to read, from the ground as it is now or, where that has changed since the original
//! built its own, from the heights kept of it (`crate::farm_ground`).

use crate::farm_ground::Heights;
use crate::scalar::X87;
use crate::units::{FARM, Unit};
use crate::world::World;
use model::Model;

/// The widest footprint and the most lines a tile a mesh is made for; past either the graphic's
/// model stands in. The game's one Farm is within both.
const TILES_MAX: u32 = 6;
const ROWS_MAX: u32 = 4;
/// The places round the circle.
const PLACES: u8 = 64;
/// How far above the terrain the mesh lies (`DAT_0082b7e4`).
const LIFT: f32 = f32::from_bits(0x3a83_126f);
/// A step round the circle in radians, as it is added up (`DAT_0082b844`).
const PLACE_ANGLE: f32 = f32::from_bits(0x3dc9_0fdb);

/// Every triangle of a mesh made and not yet built (004e6fc4 to 004e7043; `0x38d1b717`): one
/// stands for them all, since they are the same.
const UNBUILT: [[f32; 3]; 3] = [[0.0; 3], [1.0e-4, 0.0, 0.0], [0.0, 1.0e-4, 0.0]];

/// Bytes of a vertex, of a triangle, and of one model without either: its header and seven
/// counts, an empty name, the centre, the level's count, a material (two empty strings and five
/// words), the frame's radius, transformation and box.
const VERTEX_BYTES: usize = 32;
const TRIANGLE_BYTES: usize = 12;
const PLAIN_BYTES: usize = 8 + 28 + 4 + 12 + 4 + 28 + 4 + 64 + 24;
/// Vertices of the largest ground and of the largest stalks.
const GROUND_MAX: usize = ((TILES_MAX + 1) * (TILES_MAX + 1)) as usize;
const STALKS_MAX: usize = (TILES_MAX * ROWS_MAX * 2 * (TILES_MAX + 1)) as usize;
const GROUND_TRIANGLES: usize = (TILES_MAX * TILES_MAX * 2) as usize;
const STALK_TRIANGLES: usize = GROUND_TRIANGLES * ROWS_MAX as usize;
const MESH_BYTES: usize = 2 * PLAIN_BYTES
    + (GROUND_MAX + STALKS_MAX) * VERTEX_BYTES
    + (GROUND_TRIANGLES + STALK_TRIANGLES) * TRIANGLE_BYTES;
const _: () = assert!(GROUND_MAX <= STALKS_MAX, "one buffer holds either's vertices");

/// What the farm effect's record says of the stalks (`dbgfxeffects`, type 41): their height
/// (0x7c), lines a tile (0x90), swing (0xb4) and the milliseconds of a step (0xb0).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Stalks {
    pub height: f32,
    pub rows: u32,
    pub swing: f32,
    pub milliseconds: f32,
}

impl Stalks {
    /// Reads the record at `position` of `dbgfxeffects.dat`, `None` if it is no farm's or its
    /// numbers are none a mesh is made of.
    pub fn read(table: &db::Table<'_>, position: u32) -> Option<Stalks> {
        const FARM_EFFECT: u32 = 41;
        let record = table.record(position)?;
        let word = |at: usize| -> Option<u32> {
            Some(u32::from_le_bytes(record.bytes.get(at..at + 4)?.try_into().ok()?))
        };
        if word(0x6c)? != FARM_EFFECT {
            return None;
        }
        let float = |at: usize| word(at).map(f32::from_bits).filter(|v| v.is_finite());
        let found = Stalks {
            height: float(0x7c)?,
            rows: word(0x90)?,
            swing: float(0xb4)?,
            milliseconds: float(0xb0)?,
        };
        let sound = (1..=ROWS_MAX).contains(&found.rows) && found.milliseconds > 0.0;
        assert!(!sound || found.height.is_finite(), "a height");
        assert!(!sound || found.rows > 0, "lines of stalks");
        sound.then_some(found)
    }
}

/// Where a finished Farm's stalks are in their swing: the share of the step under way (`+0xa4`),
/// and the places of the odd columns' tops (`+0xa8`, going back) and the even ones' (`+0xac`),
/// once the first step is done.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Sway {
    pub(crate) progress: f32,
    pub(crate) back: u8,
    pub(crate) forward: u8,
    pub(crate) moved: bool,
    /// Its death animation gave the body its graphic's model back, and no update of the effect
    /// has given it the mesh again since.
    pub(crate) taken: bool,
    /// Its effect has ended: a dead Farm nobody remembered at an update.
    pub(crate) ended: bool,
    /// It never had an effect: the file it came from lists none (`crate::farm_effects`), so its
    /// body has its own scale too.
    pub(crate) bare: bool,
}

impl Sway {
    /// An update of `milliseconds` (004e7796 to 004e780d): a step at most.
    fn step(&mut self, stalks: &Stalks, milliseconds: f32) {
        assert!(milliseconds >= 0.0 && stalks.milliseconds > 0.0, "time runs on");
        assert!(self.sound(), "the swing the last update or a save left");
        let sum = X87::load(milliseconds) / stalks.milliseconds + self.progress;
        self.progress = sum.store();
        if sum > 1.0 {
            self.progress = (sum - 1.0).store();
            self.back = self.back.checked_sub(1).unwrap_or(PLACES - 1);
            self.forward = (self.forward + 1) % PLACES;
            self.moved = true;
        }
        assert!(self.back < PLACES && self.forward < PLACES, "on the circle");
        assert!(self.progress >= 0.0, "a share of a step");
    }

    /// Whether a saved swing is one an update can leave.
    pub(crate) fn sound(&self) -> bool {
        let share = self.progress.is_finite() && self.progress >= 0.0;
        share && self.back < PLACES && self.forward < PLACES
    }
}

/// How far from their feet the tops at `place` stand, over a footprint of `size` tiles
/// (004e68aa): the angles are added up from 0, a stored float at a time.
fn top_at(stalks: &Stalks, size: f32, place: u8) -> (f32, f32) {
    assert!(place < PLACES && size > 0.0, "a place on the circle");
    let radius = (X87::load(1.0) / size * stalks.swing).store();
    let mut angle = 0.0f32;
    for _ in 0..place {
        angle = (X87::load(angle) + PLACE_ANGLE).store();
    }
    let along = (X87::load(crate::scalar::cos(angle)) * radius).store();
    let turned = (X87::load(crate::scalar::HALF_PI) - angle).store();
    let across = (X87::load(crate::scalar::cos(turned)) * radius).store();
    assert!(along.is_finite() && across.is_finite(), "a place");
    (along, across)
}

/// A model file being written.
struct Writer {
    bytes: [u8; MESH_BYTES],
    at: usize,
}

impl Writer {
    fn put(&mut self, bytes: &[u8]) {
        assert!(self.at + bytes.len() <= MESH_BYTES, "the largest mesh fits");
        self.bytes[self.at..self.at + bytes.len()].copy_from_slice(bytes);
        self.at += bytes.len();
    }

    fn words(&mut self, words: &[u32]) {
        words.iter().for_each(|word| self.put(&word.to_le_bytes()));
        assert_eq!(self.at % 4, 0, "whole words");
    }

    fn point(&mut self, point: [f32; 3]) {
        point.iter().for_each(|v| self.put(&v.to_le_bytes()));
        assert!(point.iter().all(|v| v.is_finite()), "a point of the mesh");
    }

    /// One model of one frame, one level and one material: its centre, radius and box as
    /// `GEModel::ComputeBoundingVolumes` (`lle` 1003136e) takes them from the vertices.
    fn model(&mut self, points: &[[f32; 3]], count: u32, triangles: Triangles, children: u32) {
        assert!(!points.is_empty(), "a mesh has a vertex to measure from");
        let vertices = u32::try_from(points.len()).expect("a small mesh");
        self.put(b"SSMF");
        self.put(&[2, 0, 0, 0]);
        self.words(&[count, vertices, 0, 1, 1, children, 1, 0]);
        let mut bounds = [points[0]; 2];
        for point in points {
            for k in 0..3 {
                // A corner below the least is not asked whether it is above the greatest.
                if point[k] < bounds[0][k] {
                    bounds[0][k] = point[k];
                } else if bounds[1][k] < point[k] {
                    bounds[1][k] = point[k];
                }
            }
        }
        let [min, max] = bounds;
        let centre =
            [0, 1, 2].map(|k| (X87::load((X87::load(max[k]) + min[k]).store()) * 0.5).store());
        let far = points.iter().fold(0.0f32, |far, point| {
            let squared = crate::physical::distance_squared(centre, *point).store();
            if far < squared { squared } else { far }
        });
        self.point(centre);
        self.words(&[count]);
        (0..count).for_each(|which| self.words(&triangles(which)));
        // The material: no name, no frame, the level's triangles, its vertices, no texture.
        self.words(&[0, 0, 0, count, 0, vertices, 0]);
        self.words(&[X87::load(far).sqrt().store().to_bits()]);
        for point in points {
            self.point(*point);
            self.words(&[0; 5]);
        }
        for k in 0..16 {
            self.words(&[if k % 5 == 0 { 1.0f32.to_bits() } else { 0 }]);
        }
        self.point(min);
        self.point(max);
        assert!(count > 0 && vertices >= 3, "a mesh");
    }
}

/// The three vertices of a mesh's triangle.
type Triangles<'f> = &'f dyn Fn(u32) -> [u32; 3];

/// A Farm's mesh, as a model file.
pub(crate) struct Mesh(Writer);

impl Mesh {
    /// The mesh as the engine's test reads it.
    pub(crate) fn model(&self) -> Model<'_> {
        let (model, _) = Model::parse(&self.0.bytes[..self.0.at]).expect("a mesh as written");
        assert!(model.children == 1, "the ground holds the stalks");
        assert!(model.frames == 1, "a frame");
        model
    }
}

impl World<'_> {
    /// Farm `index`'s death animation starts: its body has its graphic's model again
    /// (`FUN_005efd6d`), but a foundation's not yet begun (`+0x345`), until the effect's next
    /// update. So a shot over a Farm that died earlier in the tick meets no stalks.
    pub(crate) fn farm_falls(&mut self, index: u32) {
        let unit = self.unit_mut(index);
        assert!(!unit.alive, "only the dead fall");
        if unit.class == FARM && !crate::sight::waiting_to_begin(unit) {
            unit.stalks.taken = true;
        }
        assert!(unit.class == FARM || !unit.stalks.taken, "a Farm's alone");
    }

    /// Unit `unit`'s mesh if it is a Farm, a site's without its stalks; `None` for any other,
    /// and without the farm effect's record.
    pub(crate) fn farm_mesh(&self, unit: &Unit) -> Option<Mesh> {
        let stalks = self.models?.stalks?;
        let size = self.farm_body_scale(unit)?;
        let tiles = self.class_of(unit).tile_size;
        assert!(size > 0.0, "a body to divide by");
        if !(1..=TILES_MAX).contains(&tiles) || unit.held || unit.stalks.taken {
            return None;
        }
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "the footprint's low corner, on the map"
        )]
        let low = ((unit.x - size * 0.5) as u32, (unit.y - size * 0.5) as u32);
        // The ground it was made on, where the map's has changed since (`crate::farm_ground`).
        let kept = self.farm_grounds.of(unit.id);
        let site = self.farm_site((low, tiles, size), kept.map(|kept| &kept.ground))?;
        #[allow(clippy::large_stack_arrays, reason = "one mesh, for one shot over a farm")]
        let mut writer = Writer { bytes: [0; MESH_BYTES], at: 0 };
        let mut points = [[0.0f32; 3]; STALKS_MAX];
        let count = self.ground_points(&site, &mut points)?;
        assert!(count >= 4, "a corner at each end");
        let across = tiles + 1;
        writer.model(
            &points[..count],
            2 * tiles * tiles,
            &|which| {
                let at = which / 2 + which / 2 / tiles;
                match which % 2 {
                    0 => [at + across, at + 1, at + across + 1],
                    _ => [at + across, at, at + 1],
                }
            },
            1,
        );
        if unit.foundation {
            writer.model(&UNBUILT, 1, &|_| [0, 1, 2], 0);
            return Some(Mesh(writer));
        }
        let up = kept.and_then(|kept| kept.stalks.as_ref());
        let site = self.farm_site((low, tiles, size), up)?;
        let count = self.stalk_points(&site, &stalks, &unit.stalks, &mut points)?;
        writer.model(
            &points[..count],
            2 * tiles * tiles * stalks.rows,
            &|which| {
                // A line's tops, then its feet.
                let (line, column) = (which / 2 / tiles, which / 2 % tiles);
                let top = line * 2 * across + column;
                match which % 2 {
                    0 => [top + across, top, top + across + 1],
                    _ => [top, top + 1, top + across + 1],
                }
            },
            0,
        );
        assert!(writer.at <= MESH_BYTES, "within the buffer");
        Some(Mesh(writer))
    }

    /// The footprint from `low`, `tiles` a side and `size` as a float, on the `kept` heights or
    /// the map's.
    fn farm_site<'k>(
        &self,
        (low, tiles, size): ((u32, u32), u32, f32),
        kept: Option<&'k Heights>,
    ) -> Option<Site<'k>> {
        assert!(tiles > 0 && size > 0.0, "a footprint");
        let base = match kept {
            Some(kept) => kept.corner(0, tiles - 1),
            None => self.map.vertex_height(low.0, low.1 + tiles - 1)?,
        };
        assert!(base.is_finite(), "a height");
        Some(Site { low, tiles, size, base, kept })
    }

    /// The ground's vertices into `points`, from the footprint's last line of corners to its
    /// first (004e5473 to 004e5beb); how many. `None` off the map.
    fn ground_points(&self, site: &Site, points: &mut [[f32; 3]]) -> Option<usize> {
        assert!(site.tiles <= TILES_MAX, "corners the buffer holds");
        let share = (X87::load(1.0) / site.size).store();
        let mut count = 0;
        for row in (0..=site.tiles).rev() {
            for column in 0..=site.tiles {
                let height = match site.kept {
                    Some(kept) => kept.corner(column, row),
                    None => self.map.vertex_height(site.low.0 + column, site.low.1 + row)?,
                };
                let above = (X87::load(height) - site.base + LIFT).store();
                points[count] = [
                    site.along(column, share),
                    site.along(row, share),
                    (X87::load(above) * share).store(),
                ];
                count += 1;
            }
        }
        assert_eq!(count, crate::map::index((site.tiles + 1) * (site.tiles + 1)));
        assert!(share > 0.0, "a share of the footprint");
        Some(count)
    }

    /// The stalks' vertices into `points`, a line's tops and then its feet (004e6057 to
    /// 004e67e4), the tops where the wind has them (004e782e to 004e78be); how many. A card's
    /// far foot is not rounded before it is shrunk, where its near one is.
    fn stalk_points(
        &self,
        site: &Site,
        stalks: &Stalks,
        sway: &Sway,
        points: &mut [[f32; 3]],
    ) -> Option<usize> {
        let share = (X87::load(1.0) / site.size).store();
        assert!((1..=ROWS_MAX).contains(&stalks.rows), "lines the buffer holds");
        let apart = (X87::load(1.0) / X87::load_double(f64::from(stalks.rows))).store();
        let tops = [sway.forward, sway.back].map(|place| top_at(stalks, site.size, place));
        let half = (X87::load(site.size) * -0.5).store();
        let across = crate::map::index(site.tiles + 1);
        let mut line = 0;
        for row in (0..site.tiles).rev() {
            let last = X87::load_double(f64::from(site.low.1 + row));
            let mut y = (last - apart + 1.0).store();
            for _ in 0..stalks.rows {
                let place = X87::load(half) + y - X87::load_double(f64::from(site.low.1));
                let place = (place * share).store();
                for column in 0..=site.tiles {
                    #[allow(clippy::cast_precision_loss, reason = "a tile under 512, as fild")]
                    let x = (site.low.0 + column) as f32;
                    let height = match site.kept {
                        Some(kept) => kept.along(column, y, site.low.1),
                        None => self.map.mesh_height(x, y)?,
                    };
                    let foot = height - site.base + LIFT;
                    // Each card writes its near and its far corners, and the next one its near
                    // ones over them: only the last column keeps a far corner.
                    let foot = if column < site.tiles { X87::load(foot.store()) } else { foot };
                    let at = line * 2 * across + crate::map::index(column);
                    let along = site.along(column, share);
                    points[at + across] = [along, place, (foot * share).store()];
                    let top = ((X87::load(stalks.height) + foot) * share).store();
                    let (dx, dy) = tops[crate::map::index(column % 2)];
                    points[at] = if sway.moved {
                        [(X87::load(along) + dx).store(), (X87::load(place) + dy).store(), top]
                    } else {
                        [along, place, top]
                    };
                }
                y = (X87::load(y) - apart).store();
                line += 1;
            }
        }
        assert_eq!(line, crate::map::index(site.tiles * stalks.rows), "every line");
        Some(line * 2 * across)
    }

    /// The farm effects' update, after the units' (`EEE3DFarm::Update` 004e76be): each finished
    /// Farm's stalks move on. A dead one's do too, and it has the mesh for a body again, while a
    /// player remembers it; else its effect ends, for good.
    pub(crate) fn sway_farms(&mut self) {
        let Some(stalks) = self.models.and_then(|table| table.stalks) else { return };
        let milliseconds = self.step.milliseconds;
        assert!(milliseconds > 0.0, "time runs forward");
        let mut at = 0;
        // Each slot once: the walk goes up.
        while let Some(index) = self.marked_from(crate::rosters::Mark::Farm, at) {
            at = index + 1;
            let farm = self.units()[crate::map::index(index)];
            // Whether a body still lies there is not asked: a Farm killed before its own turn in
            // the tick is dead and queued for delete by now, and its effect outlives it.
            if farm.class != FARM || farm.stalks.ended {
                continue;
            }
            // Only while a player's image of it lies on its tile (`HasEntryWithId_0040e218` at
            // 004e7726).
            let ends = !farm.alive && !self.imaged_now(index);
            let unit = self.unit_mut(index);
            if ends {
                unit.stalks.ended = true;
                continue;
            }
            unit.stalks.taken = false;
            if !unit.foundation {
                let first = unit.stalks == Sway::default();
                unit.stalks.step(&stalks, milliseconds);
                if first {
                    self.raise_stalks(index);
                }
            }
            assert!(at > index, "the walk goes up");
        }
    }
}

/// A Farm's footprint: its low corner, its side in tiles and as a float, and the height its mesh
/// is measured from.
struct Site<'k> {
    low: (u32, u32),
    tiles: u32,
    size: f32,
    base: f32,
    /// The heights the mesh was made on, where they are not the map's.
    kept: Option<&'k Heights>,
}

impl Site<'_> {
    /// Corner `step` along a side, in shares of the footprint about its middle.
    fn along(&self, step: u32, share: f32) -> f32 {
        let half = (X87::load(self.size) * -0.5).store();
        let along = ((X87::load_double(f64::from(step)) + half) * share).store();
        assert!(step <= self.tiles, "a corner of the footprint");
        assert!(along.abs() <= 0.5 + 1.0e-5, "about its middle");
        along
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use crate::physical::{Body, intersects};
    use crate::world::tests::Fixture;

    const STALKS: Stalks = Stalks { height: 0.3, rows: 3, swing: 0.05, milliseconds: 100.0 };

    /// A fixture whose Farm is `tiles` tiles wide.
    fn fields(tiles: u32) -> Fixture {
        let mut fixture = Fixture::new();
        while fixture.classes.len() <= usize::from(FARM) {
            fixture.classes.push(fixture.classes[1]);
        }
        fixture.classes[usize::from(FARM)].tile_size = tiles;
        fixture
    }

    /// A finished Farm of two tiles on ground that rises along x: its ground and stalks where
    /// 004e4f4a and 004e5ce1 put them, measured from the corner at its low x and last row; the
    /// site has the ground alone.
    #[test]
    fn a_farm_has_its_effects_mesh() {
        let mut fixture = fields(2);
        let mut world = fixture.world(3);
        for at in 0..13 * 13 {
            assert!(world.map.restore_height(at, (at % 13) as f32 * 0.25 + 0.5));
        }
        let mut table = crate::models::Table::new(&[], &[], &[]);
        table.stalks = Some(STALKS);
        world.models = Some(table);
        let id = world.spawn(0, FARM, 6.0, 6.0, None).unwrap();
        let farm = *world.unit(id).unwrap();
        let mesh = world.farm_mesh(&farm).expect("its mesh");
        let ground = mesh.model();
        assert_eq!((ground.vertices, ground.material_triangles(0, 0)), (9, (0, 8)));
        assert_eq!(ground.vertex(0, 0).position, [-0.5, 0.5, 0.0005], "the last line first");
        assert_eq!(ground.vertex(0, 8).position, [0.5, -0.5, 0.2505], "half a tile up in all");
        assert_eq!(ground.centre()[..2], [0.0, 0.0]);
        let stalks = ground.child(0);
        assert_eq!((stalks.vertices, stalks.material_triangles(0, 0)), (36, (0, 24)));
        let (top, foot) = (stalks.vertex(0, 0).position, stalks.vertex(0, 3).position);
        assert_eq!((top[0], top[1]), (foot[0], foot[1]), "upright");
        assert!((top[2] - foot[2] - 0.15).abs() < 1.0e-6, "0.3 tiles of two");
        assert!((foot[1] - 1.0 / 3.0).abs() < 1.0e-6, "a third of a tile from the end");
        assert_eq!(stalks.triangle(0, 1), [0, 1, 4], "the card's other half");
        let site = Unit { foundation: true, ..farm };
        let mesh = world.farm_mesh(&site).expect("a site's ground");
        assert_eq!(mesh.model().vertex(0, 8).position, [0.5, -0.5, 0.2505], "the same ground");
        assert_eq!(mesh.model().child(0).vertices, 3, "and no stalks");
    }

    /// The emulator's game 40002 at tick 2195: a shell coming down on a Farm still being built
    /// (191 of 200 hit points), a tenth of a tile over its ground, flies on (0061f8c4 answers 0:
    /// the site's model is its effect's flat ground, its box 0.0005 high at 0.0005), where the
    /// graphic's plate, 0.095 high, stopped it. The finished Farm's stalks do.
    #[test]
    fn a_shell_flies_on_over_a_farm_being_built() {
        let mut fixture = fields(2);
        let mut world = fixture.world(3);
        let mut table = crate::models::Table::new(&[], &[], &[]);
        table.stalks = Some(STALKS);
        world.models = Some(table);
        let id = world.spawn(0, FARM, 6.0, 6.0, None).unwrap();
        let farm = *world.unit(id).unwrap();
        let most = world.class_of(&farm).hit_points;
        let site = Unit { foundation: true, begun: true, hit_points: most, ..farm };
        let waiting = Unit { begun: false, ..site };
        #[allow(clippy::large_stack_arrays, reason = "one body in a test")]
        let mut shell = Writer { bytes: [0; MESH_BYTES], at: 0 };
        let corners = [[-0.1, -0.2, 0.0], [0.1, -0.2, 0.0], [0.0, 0.2, 0.0]];
        shell.model(&corners, 1, &|_| [0, 1, 2], 0);
        let (model, _) = Model::parse(&shell.bytes[..shell.at]).unwrap();
        let meets = |unit: &Unit, above: f32| {
            let z = farm.z + above;
            let transform = [1.0, 0.0, 0.0, 6.2, 0.0, 1.0, 0.0, 5.9, 0.0, 0.0, 1.0, z];
            world.meets(&Body { transform, model, frame: 0, scale: 1.0 }, None, unit)
        };
        assert!(meets(&farm, 0.1), "the finished Farm's stalks");
        assert!(!meets(&site, 0.1) && !meets(&waiting, 0.1), "over the bare ground");
        assert!(meets(&site, 0.001), "but the ground itself is struck");
    }

    /// A Farm that dies has its graphic's model for a body, not its effect's mesh
    /// (`FUN_005efd6d`), so an arrow over its stalks flies on: for good when nobody remembers it
    /// at the effects' update (004e76be, 0040e218; the mixed game 313, tick 8702), and until that
    /// update when an enemy's fog holds it (deathmatch 1135, tick 5499: the arrow comes by later
    /// in the tick the Farm died). One killed without the animation keeps the mesh, and so does a
    /// foundation not yet begun.
    #[test]
    fn a_dead_farm_is_its_graphics_model() {
        for remembered in [false, true] {
            let mut fixture = fields(2);
            fixture.classes[usize::from(FARM)].unit_class = 2;
            fixture.classes[usize::from(FARM)].model_scale = 1.0;
            let mut world = fixture.world(3);
            let mut table = crate::models::Table::new(&[], &[], &[]);
            table.stalks = Some(STALKS);
            world.models = Some(table);
            let id = world.spawn(0, FARM, 6.0, 6.0, None).unwrap();
            let index = world.index_of(id).unwrap();
            let farm = *world.unit(id).unwrap();
            // Its owner explored the ground; player 1 did too where it is to remember the Farm,
            // and lost sight of it.
            world.footprint_sight(&farm, 0, true);
            if remembered {
                world.footprint_sight(&farm, 1, true);
                world.update_fog_images();
                world.footprint_sight(&farm, 1, false);
            }
            world.update_fog_images();
            let farm = *world.unit(id).unwrap();
            assert_eq!(crate::remembered::fog_image(&world, &farm, 1), remembered, "an image");
            let meshed = |world: &World<'_>| world.farm_mesh(&world.units()[0]).is_some();
            assert!(index == 0 && meshed(&world), "a living Farm's");
            let body = world.unit_mut(index);
            (body.alive, body.hit_points) = (false, 0);
            assert!(meshed(&world), "without the death animation");
            world.fall(index);
            assert!(!meshed(&world), "the graphic's model for the rest of the tick");
            let before = world.units()[0].stalks.progress;
            world.sway_farms();
            assert_eq!(meshed(&world), remembered, "the mesh again only when remembered");
            let sway = world.units()[0].stalks;
            assert_eq!((sway.progress != before, sway.ended), (remembered, !remembered));
            world.sway_farms();
            assert_eq!(meshed(&world), remembered, "and so it stays");
        }
        let mut fixture = fields(2);
        let mut world = fixture.world(3);
        let id = world.spawn(0, FARM, 6.0, 6.0, None).unwrap();
        let index = world.index_of(id).unwrap();
        let body = world.unit_mut(index);
        (body.alive, body.hit_points, body.foundation, body.begun) = (false, 0, true, false);
        world.farm_falls(index);
        assert!(!world.units()[0].stalks.taken, "a foundation not yet begun keeps its model");
    }

    /// A Farm killed before its own turn in the tick has no body left when the effects update,
    /// and is deleted soon after. The effect asks only for its hit points and an image
    /// (004e76be), so one that is remembered has its stalks again for the next tick's shots
    /// (powers 905: killed at tick 21,050, struck among the stalks at 21,051).
    #[test]
    fn a_remembered_farm_without_a_body_has_its_stalks_again() {
        for remembered in [false, true] {
            let mut fixture = fields(2);
            fixture.classes[usize::from(FARM)].unit_class = 2;
            fixture.classes[usize::from(FARM)].model_scale = 1.0;
            let mut world = fixture.world(3);
            let mut table = crate::models::Table::new(&[], &[], &[]);
            table.stalks = Some(STALKS);
            world.models = Some(table);
            let id = world.spawn(0, FARM, 6.0, 6.0, None).unwrap();
            let index = world.index_of(id).unwrap();
            let farm = *world.unit(id).unwrap();
            if remembered {
                world.footprint_sight(&farm, 1, true);
                world.update_fog_images();
                world.footprint_sight(&farm, 1, false);
            }
            world.update_fog_images();
            let body = world.unit_mut(index);
            (body.alive, body.hit_points) = (false, 0);
            world.fall(index);
            world.unit_mut(index).corpse = 0;
            for deleted in [false, true] {
                world.unit_mut(index).deleted = deleted;
                world.sway_farms();
                let sway = world.units()[crate::map::index(index)].stalks;
                assert_eq!((sway.taken, sway.ended), (!remembered, !remembered), "by the image");
            }
        }
    }

    /// A player's image of a Farm is made as the last of it leaves its sight, if the Farm still
    /// has hit points then (0040e41e), and its death takes none away (00616c31). So a Farm lost
    /// from sight and then killed in one tick has its stalks again at that tick's end, and one
    /// killed first, then lost, has not.
    #[test]
    fn a_farm_lost_from_sight_in_the_tick_it_dies_is_remembered() {
        for lost_first in [true, false] {
            let mut fixture = fields(2);
            fixture.classes[usize::from(FARM)].unit_class = 2;
            fixture.classes[usize::from(FARM)].model_scale = 1.0;
            let mut world = fixture.world(3);
            let mut table = crate::models::Table::new(&[], &[], &[]);
            table.stalks = Some(STALKS);
            world.models = Some(table);
            let id = world.spawn(0, FARM, 6.0, 6.0, None).unwrap();
            let index = world.index_of(id).unwrap();
            let farm = *world.unit(id).unwrap();
            world.footprint_sight(&farm, 1, true);
            world.update_fog_images();
            if lost_first {
                world.footprint_sight(&farm, 1, false);
            }
            world.unit_mut(index).hit_points = 0;
            world.kill_as(index, crate::units::Killed::Dying);
            if !lost_first {
                world.footprint_sight(&farm, 1, false);
            }
            assert!(world.units()[0].stalks.taken, "the graphic's model as it falls");
            world.sway_farms();
            let sway = world.units()[0].stalks;
            assert_eq!((sway.taken, sway.ended), (!lost_first, !lost_first), "by the order");
        }
    }

    /// The wind (004e76be): at 50 ms a tick and 100 a step the share reaches 1 without passing it
    /// at the second update and steps at the third, then at every other. The even tops go
    /// forward and the odd ones back, round the 64 places.
    #[test]
    fn the_stalks_step_round_their_circle() {
        let mut sway = Sway::default();
        let mut moves = std::vec::Vec::new();
        for update in 1..=7 {
            let before = sway.forward;
            sway.step(&STALKS, 50.0);
            if sway.forward != before {
                moves.push(update);
            }
        }
        assert_eq!(moves, [3, 5, 7]);
        assert_eq!((sway.forward, sway.back, sway.moved), (3, 61, true));
        assert_eq!(top_at(&STALKS, 2.0, 0).0, 0.025, "a share of the footprint");
        assert!((top_at(&STALKS, 2.0, 16).1 - 0.025).abs() < 1.0e-5, "a quarter round");
        for _ in 0..122 {
            sway.step(&STALKS, 50.0);
        }
        assert_eq!((sway.forward, sway.back), (0, 0), "all the way");
    }

    /// A small body a tenth of a tile above a farm meets its stalks, and one half a tile above
    /// meets nothing (seed 50004 of the emulator: the port's shell flew on through the crops).
    #[test]
    fn a_shell_among_the_stalks_strikes_the_farm() {
        let mut fixture = fields(2);
        let mut world = fixture.world(3);
        let mut table = crate::models::Table::new(&[], &[], &[]);
        table.stalks = Some(STALKS);
        world.models = Some(table);
        let id = world.spawn(0, FARM, 6.0, 6.0, None).unwrap();
        for _ in 0..3 {
            world.sway_farms();
        }
        let farm = *world.unit(id).unwrap();
        assert!(farm.stalks.moved, "in the wind");
        let mesh = world.farm_mesh(&farm).unwrap();
        #[allow(clippy::large_stack_arrays, reason = "one body in a test")]
        let mut shell = Writer { bytes: [0; MESH_BYTES], at: 0 };
        let corners = [[-0.1, -0.2, 0.0], [0.1, -0.2, 0.0], [0.0, 0.2, 0.0]];
        shell.model(&corners, 1, &|_| [0, 1, 2], 0);
        let (model, _) = Model::parse(&shell.bytes[..shell.at]).unwrap();
        let ground = farm.z;
        let meets = |above: f32| {
            let transform = [1.0, 0.0, 0.0, 6.2, 0.0, 1.0, 0.0, 5.9, 0.0, 0.0, 1.0, ground + above];
            let body = Body { transform, model, frame: 0, scale: 1.0 };
            let target = (&mesh.model(), &world.placement(&farm), 0);
            intersects(&body, target, None, 2, [2.0; 3])
        };
        assert!(meets(0.1), "among the stalks");
        assert!(!meets(0.5), "over them");
    }
}
