//! The live view's command confirmations (`view::confirmations`, `notes/rendering.md` 10.9):
//! the ring a right click leaves where it ordered the selection, loaded from the user's files
//! and fed from the person's clicks. The world is only read.
//!
//! `EEAMouseClick::IssueRightClickOrder` (00403cf1) ends every order it gives a selection by
//! making record 0xd3 ("Mouse Click Unit") on the unit under the cursor when there is one that
//! lives, or that holds a resource and is not of unit class 6 or 22 (`+0x3c`, `+0x40`,
//! `class+0x4b4`), and record 0xd1 ("Mouse Click No Unit") otherwise, at the point clicked on
//! the ground there (`GETerrainMesh::GetMeshZ` on the map, 0 off it, held at 0 or above), through
//! `FUN_004fb6d4`, shown only to the person who clicked (the effect's `+0x2d` and `+0x20`). The
//! minimap's orders go through it with no unit (00403542).

use view::confirmations::{CONFIRMATIONS_MAX, Confirmation, Frames, Look, On, Picture};

/// The two records a right click makes.
pub const CLICK_UNIT: u16 = 0xd3;
pub const CLICK_GROUND: u16 = 0xd1;
/// Clicks that wait at most for the effects to take them (a frame's worth, in practice).
pub const CLICKS_MAX: usize = 8;
/// Bytes of a `dbgfxeffects` record.
const RECORD_BYTES: u32 = 232;
/// Unit classes whose bodies with a resource left make no ring on themselves (`class+0x4b4`).
const RINGLESS_CLASSES: [i32; 2] = [6, 22];

const _: () = assert!(RECORD_BYTES as usize == view::effects::RECORD_BYTES);
const _: () = assert!(CLICK_UNIT == 211 && CLICK_GROUND == 209 && CLICKS_MAX <= CONFIRMATIONS_MAX);

/// A right click that ordered the selection: the point on the ground, and the unit it fell on
/// when that unit takes a ring.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Click {
    pub at: (f32, f32),
    pub unit: Option<u32>,
    /// The person is at war with the unit's owner, which is neither the person nor the world.
    pub enemy: bool,
}

impl Click {
    /// The click at `at` on `target`, as the order saw it.
    pub fn new(at: (f32, f32), target: Option<crate::orders::Target>) -> Click {
        let ringed =
            target.filter(|t| t.living || (t.stock && !RINGLESS_CLASSES.contains(&t.unit_class)));
        let click = Click {
            at,
            unit: ringed.map(|t| t.id),
            enemy: ringed.is_some_and(|t| t.war && !t.world && !t.ours),
        };
        assert!(at.0.is_finite() && at.1.is_finite(), "a point");
        assert!(!click.enemy || click.unit.is_some(), "an enemy is a unit");
        click
    }
}

/// A texture's picture: width, height, `0xAARRGGBB` texels.
type Image = (u32, u32, Vec<u32>);

/// The rings' records, their graphic's frames, the three textures, and the rings
/// alive.
#[derive(Debug, Default)]
pub struct Rings {
    /// Each record's look, by record position (none for other records).
    looks: Vec<Option<(Look, Frames)>>,
    path: Option<Image>,
    unit: Option<Image>,
    click: Vec<Image>,
    pub alive: Vec<Confirmation>,
    /// How many of the world's order markers (`game::order_markers`) the rings have taken;
    /// none before the first frame, which takes none of those already made.
    markers_seen: Option<u32>,
}

impl Rings {
    /// Loads every command confirmation record and its graphic from the user's files under
    /// `root`; whatever is missing leaves the rings undrawn, never an error.
    pub fn load(root: &std::path::Path) -> Rings {
        let db = root.join("game/data/db");
        let bytes = std::fs::read(db.join("dbgfxeffects.dat")).unwrap_or_default();
        let table = db::Table::parse(&bytes, RECORD_BYTES).ok();
        let count = table.as_ref().map_or(0, db::Table::count);
        let graphics = crate::effects::graphic_animations(&db);
        let mut looks = Vec::new();
        for n in 0..count {
            let look = table.as_ref().and_then(|t| t.record(n)).and_then(|r| Look::read(r.bytes));
            let graphic = look.and_then(|l| usize::try_from(l.graphic).ok());
            let frames = graphic.and_then(|g| graphics.get(g)).map_or(
                Frames { first: 0, last: 0, milliseconds: 0 },
                |a| Frames { first: a.first, last: a.last, milliseconds: a.milliseconds },
            );
            let found = graphic.and_then(|g| graphics.get(g));
            let alpha_above = found.map_or(0, |a| a.alpha_above);
            looks.push(look.map(|l| (Look { alpha_above, ..l }, frames)));
        }
        let textures = root.join("game/data/textures");
        let rings = Rings {
            looks,
            path: crate::scene::picture(&textures.join("pathcommandconfirmation.sst")),
            unit: crate::scene::picture(&textures.join("unitcommandconfirmation.sst")),
            click: crate::scene::pictures(&textures.join("clickcommandconfirmation.sst")),
            alive: Vec::new(),
            markers_seen: None,
        };
        assert_eq!(rings.looks.len(), count as usize, "a slot per record");
        assert!(rings.alive.is_empty(), "none alive yet");
        rings
    }

    /// Record `record`'s look and its graphic's frames, when it is a ring.
    pub fn look(&self, record: u16) -> Option<(Look, Frames)> {
        let found = self.looks.get(usize::from(record)).copied().flatten();
        assert!(found.is_none() || usize::from(record) < self.looks.len(), "a record");
        found
    }

    /// One frame: the person's `clicks` make their rings (taken from it), and the orders
    /// `player` gave its groups theirs, then every ring steps by `elapsed` milliseconds, each
    /// on a unit following it.
    pub fn feed(
        &mut self,
        clicks: &mut Vec<Click>,
        (world, units, player): (&game::world::World<'_>, &crate::scene::Units, u8),
        elapsed: f32,
    ) {
        self.take_markers(world, units, player);
        for click in clicks.drain(..) {
            let record = if click.unit.is_some() { CLICK_UNIT } else { CLICK_GROUND };
            let Some((look, frames)) = self.look(record) else { continue };
            let map = world.map();
            let height = map.height_at(click.at.0, click.at.1).unwrap_or(0.0).max(0.0);
            let unit = click.unit.and_then(|id| world.unit(id));
            let on = unit.map_or(On::Ground, |u| On::Unit {
                selection_size: units.selection_sizes.get(&u.class).copied().unwrap_or(0.0),
                enemy: click.enemy,
                path: None,
            });
            let at = [click.at.0, click.at.1, height];
            let mut ring = Confirmation::new(record, &look, (at, on), frames);
            ring.unit = unit.map(|u| u.id);
            if self.alive.len() == CONFIRMATIONS_MAX {
                self.alive.remove(0);
            }
            self.alive.push(ring);
        }
        let mut alive = std::mem::take(&mut self.alive);
        alive.retain_mut(|ring| {
            let Some((look, frames)) = self.look(ring.record) else { return false };
            let at = ring.unit.and_then(|id| world.unit(id)).map(|u| standing(world, u));
            ring.step(&look, frames, elapsed, at)
        });
        self.alive = alive;
        assert!(clicks.is_empty(), "every click taken");
        assert!(self.alive.len() <= CONFIRMATIONS_MAX, "a bounded list");
    }

    /// The order markers the world made since the last frame for `player` (`game::order_markers`,
    /// `ShowOrderMarkerEffects_004b12a2`), each a ring of its record at its point, on its unit
    /// when it names one, a path's coloured by its goal.
    fn take_markers(
        &mut self,
        world: &game::world::World<'_>,
        units: &crate::scene::Units,
        player: u8,
    ) {
        use game::order_markers::End;
        use view::confirmations::PathEnd;
        let (markers, made) = world.order_markers();
        let seen = *self.markers_seen.get_or_insert(made);
        // The markers made since `seen` are the last `made − seen` kept, at most all of them.
        let fresh = made.wrapping_sub(seen) as usize;
        let kept = (made as usize).min(game::order_markers::MARKERS_MAX);
        let start = kept.saturating_sub(fresh);
        for marker in markers.skip(start).filter(|m| m.player == player) {
            let Some((look, frames)) = self.look(marker.record) else { continue };
            let unit = marker.unit.and_then(|id| world.unit(id));
            let path = match marker.end {
                End::Place { blocked, forced } => Some(PathEnd::Place { blocked, forced }),
                End::Other { unloading } => Some(PathEnd::Other { unloading }),
                End::None => None,
            };
            let on = unit.map_or(On::Ground, |u| On::Unit {
                selection_size: units.selection_sizes.get(&u.class).copied().unwrap_or(0.0),
                enemy: false,
                path: path.map(|end| (end, marker.queue == 0)),
            });
            let mut ring = Confirmation::new(marker.record, &look, (marker.point, on), frames);
            ring.unit = unit.map(|u| u.id);
            if self.alive.len() == CONFIRMATIONS_MAX {
                self.alive.remove(0);
            }
            self.alive.push(ring);
        }
        self.markers_seen = Some(made);
        assert!(start <= kept, "within the kept");
        assert!(self.alive.len() <= CONFIRMATIONS_MAX, "a bounded list");
    }

    /// Records the rings into `list` from `camera`; `indices` is scratch of at least
    /// [`view::model::MODEL_INDICES_MAX`]. Returns the triangles recorded.
    pub fn draw<'t>(
        &'t self,
        camera: &view::scene::Camera,
        list: &mut render::command::List<'_, '_, 't>,
        indices: &mut [u16],
    ) -> u32 {
        if self.alive.is_empty() {
            return 0;
        }
        let looks = |record: u16| self.look(record).map(|(look, _)| look);
        let pictures = |picture: Picture, frame: u32| {
            let image = match picture {
                Picture::Path => self.path.as_ref(),
                Picture::Unit => self.unit.as_ref(),
                // A frame past the file's last shows the last.
                Picture::Click => self.click.get((frame as usize).min(self.click.len().max(1) - 1)),
            }?;
            let (width, height, texels) = image;
            assert_eq!(texels.len(), (*width * *height) as usize, "a whole picture");
            Some(render::raster::Texture { width: *width, height: *height, texels, levels: &[] })
        };
        let written =
            view::confirmations::draw(&self.alive, &looks, &pictures, camera, list, indices);
        assert!(self.alive.len() <= CONFIRMATIONS_MAX, "a bounded list");
        written
    }
}

/// Where a ring on `unit` stands (`EEE3DCommandConfirmation::Update` 004e2e1e): at the unit, or
/// for a tree (class `+0x619`, resource type 3) on its tile at a spot its id picks, a ninth of
/// the way across, on the ground: `(id mod 3 − 1) · size · 0.125 + size · 0.5 + tile` across
/// and `((id / 3) mod 3 − 1)` likewise along. The original's body of a complex unit stands at
/// its model's top point **[port: at the unit]**.
fn standing(world: &game::world::World<'_>, unit: &game::units::Unit) -> [f32; 3] {
    let class = world.class(unit.class);
    let Some(class) = class.filter(|c| c.resource_type == 3) else {
        return [unit.x, unit.y, unit.z];
    };
    #[allow(clippy::cast_precision_loss, reason = "small sizes, tiles and ids")]
    let (size, tile, id) = {
        let (x, y) = unit.tile();
        (class.tile_size as f32, (x as f32, y as f32), unit.id)
    };
    let step = |n: u32| {
        #[allow(clippy::cast_possible_wrap, reason = "0 to 2")]
        let offset = (n % 3) as i32 - 1;
        #[allow(clippy::cast_precision_loss, reason = "small")]
        let offset = offset as f32;
        offset * size * 0.125
    };
    let x = size * 0.5 + step(id) + tile.0;
    let y = size * 0.5 + step(id / 3) + tile.1;
    let z = world.map().height_at(x, y).unwrap_or(0.0);
    assert!(x.is_finite() && y.is_finite(), "on the tile");
    assert!(z.is_finite(), "a height");
    [x, y, z]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A click on a living enemy rings it in red; on a body with stock of unit class 22 (a
    /// fishing boat's) it rings the ground; on the ground, the ground.
    #[test]
    fn a_click_rings_what_it_fell_on() {
        let target = crate::orders::Target {
            id: 7,
            war: true,
            living: true,
            unit_class: 22,
            ..Default::default()
        };
        let click = Click::new((3.0, 4.0), Some(target));
        assert_eq!((click.unit, click.enemy), (Some(7), true));
        let body = crate::orders::Target { living: false, stock: true, ..target };
        assert_eq!(Click::new((3.0, 4.0), Some(body)).unit, None, "class 22 bodies take none");
        let carcass = crate::orders::Target { unit_class: 3, ..body };
        assert_eq!(Click::new((3.0, 4.0), Some(carcass)).unit, Some(7), "a carcass takes one");
        let world_owned = crate::orders::Target { world: true, ..target };
        assert!(!Click::new((3.0, 4.0), Some(world_owned)).enemy, "the world is no enemy");
        assert_eq!(Click::new((3.0, 4.0), None).unit, None);
    }

    /// The user's five command confirmations load their looks (the click on the ground mode 3
    /// and once, the click on a unit mode 4 and looping), and the three
    /// textures, the click's with its frames; a ring drawn from above shows through software and
    /// on each GPU that starts, the GPUs agreeing with software. Skips without `game/`.
    #[test]
    fn the_rings_load_and_draw_alike_in_software_and_on_the_gpu() {
        use crate::opengl::tests::{Gpu, both, difference};
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        if !root.join("game/data/db/dbgfxeffects.dat").exists() {
            return;
        }
        let mut rings = Rings::load(&root);
        let (ground, _) = rings.look(CLICK_GROUND).expect("the click on the ground");
        let (unit, frames) = rings.look(CLICK_UNIT).expect("the click on a unit");
        assert_eq!((ground.mode, ground.looping), (view::confirmations::Mode::Click, false));
        assert_eq!((unit.mode, unit.looping), (view::confirmations::Mode::ClickUnit, true));
        for record in [184u16, 185, 186] {
            assert!(rings.look(record).is_some(), "record {record} is a ring");
        }
        assert!(rings.path.is_some() && rings.unit.is_some() && !rings.click.is_empty());
        let on = On::Unit { selection_size: 1.0, enemy: true, path: None };
        let mut ring = Confirmation::new(CLICK_UNIT, &unit, ([8.0, 8.0, 0.0], on), frames);
        assert!(ring.step(&unit, frames, 300.0, None), "alive at 300 ms");
        let (_, ground_frames) = rings.look(CLICK_GROUND).expect("the click on the ground");
        let mut green =
            Confirmation::new(CLICK_GROUND, &ground, ([9.5, 8.5, 0.0], On::Ground), ground_frames);
        assert!(green.step(&ground, ground_frames, 300.0, None), "alive at 300 ms");
        rings.alive = vec![ring, green];
        let camera = view::scene::Camera::top_down((8.5, 8.5, 0.0), 2.0);
        let gpus = [Gpu::OpenGl, Gpu::Metal];
        for gpu in gpus.into_iter().take(if cfg!(target_os = "macos") { 2 } else { 1 }) {
            let (software, drawn) = both(gpu, (160, 120), &|list| {
                list.clear(0, 1.0);
                let mut indices = vec![0u16; view::model::MODEL_INDICES_MAX];
                assert!(rings.draw(&camera, list, &mut indices) > 0, "triangles drawn");
            });
            let red = software.iter().filter(|p| (*p >> 16) & 0xff > 0x60 && *p & 0xff < 0x40);
            assert!(red.count() > 0, "the enemy's ring shows red");
            let Some(drawn) = drawn else { continue };
            let (largest, mean, share) = difference(&software, &drawn, 16);
            eprintln!("{gpu:?} rings: max {largest}, mean {mean:.3}, {share:.4} past 16");
            assert!(mean < 1.0 && share < 0.02, "the GPU draws them as software does");
        }
    }
}
