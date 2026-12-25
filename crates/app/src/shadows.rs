//! Ground shadows for the drawn units (`view::shadow`, `notes/rendering.md` 10.3), and the
//! trees' scatter: what each class casts, read from the user's databases, and each
//! frame's shadows from the units placed for drawing.
//!
//! A class casts its graphic's shadow picture (`dbgraphics`' shadow texture) at its shadow
//! size (`dbobjects` `shadow_size`); a class without either casts none. Trees
//! (resource type 3, class `+0x619`) stand scattered by their unit id
//! (`view::shadow::plain_place`, `plain_scale`) and cast unturned shadows, none in a wood's
//! thick; everything else, mines, bushes and rocks too, stands in its footprint's middle and
//! casts its shadow turned with it.

/// The trees' resource type (class `+0x568`; `+0x619` is set where it is this).
pub const TREE: i32 = 3;

/// What one class casts.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Class {
    /// Its shadow's picture, an index into the units' pictures (`scene::Units::images`).
    pub picture: Option<usize>,
    /// Its shadow size, in tiles.
    pub size: f32,
    /// Whether its units are trees (resource type 3, class `+0x619`), the objects the frame
    /// draws apart (`FUN_00501dff`, `FUN_00502224`); any other, mines, bushes and rocks too, is
    /// drawn as units are (`BuildObjectRenderQueues_00503b83`).
    pub plain: bool,
    /// Its footprint, in tiles a side.
    pub tile_size: u32,
}

/// What a drawn unit casts: its picture, its shadow size, and whether it is a tree.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cast {
    pub picture: u32,
    pub size: f32,
    pub plain: bool,
}

/// Every graphic's shadow picture's base name (`dbgraphics`' shadow texture), empty for none,
/// by graphic.
fn graphic_shadows(db: &std::path::Path) -> Vec<String> {
    let bytes = std::fs::read(db.join("dbgraphics.dat")).unwrap_or_default();
    let mut names = Vec::new();
    let framed = db::variable::frame("dbgraphics.dat", &bytes, &mut |piece| {
        if piece.kind == "graphic_shadow_texture" {
            names.push(world_builder::files::base(piece.record.bytes));
        }
    });
    if framed.is_err() {
        names.clear();
    }
    assert!(names.iter().all(|n| !n.contains(['\\', '/'])), "base names");
    assert!(framed.is_ok() || names.is_empty(), "all or nothing");
    names
}

/// What each class casts, by class: a table looked up for every unit drawn, every frame.
#[derive(Clone, Debug, Default)]
pub struct Classes(Vec<Option<Class>>);

impl Classes {
    /// What `class` casts, if anything. Free of assertions: every unit drawn asks it.
    pub fn get(&self, class: u16) -> Option<&Class> {
        self.0.get(usize::from(class)).and_then(Option::as_ref)
    }

    /// The classes that cast.
    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.0.iter().flatten().count()
    }
}

/// Every class of `table` that casts a shadow, its picture loaded by `load` (a base name to a
/// picture's index).
pub fn classes(
    db: &std::path::Path,
    table: &db::Table<'_>,
    load: &mut dyn FnMut(&str) -> Option<usize>,
) -> Classes {
    let names = graphic_shadows(db);
    let mut found = vec![None; table.count() as usize];
    for n in 0..table.count() {
        let Some(row) = table.record(n).and_then(db::generated::dbobjects::Row::new) else {
            continue;
        };
        let Ok(class) = u16::try_from(n) else { continue };
        let size = row.shadow_size();
        let name = usize::try_from(row.graphic()).ok().and_then(|g| names.get(g));
        let Some(name) = name.filter(|n| !n.is_empty() && size.is_finite() && size > 0.0) else {
            continue;
        };
        let plain = row.resource_type() == TREE;
        let tile_size =
            u32::try_from(row.tile_size()).unwrap_or(1).clamp(1, view::farm::FARM_TILES_MAX);
        let submerged = row.unit_class() == view::shadow::SUBMERGED;
        let picture = load(name);
        if !submerged {
            found[usize::from(class)] = Some(Class { picture, size, plain, tile_size });
        }
    }
    assert!(found.iter().flatten().all(|c| c.size > 0.0), "only classes that cast");
    assert!(found.iter().flatten().all(|c| c.tile_size >= 1), "a footprint");
    Classes(found)
}

/// The tiles trees stand on, a bit a tile, for a map `side` tiles wide, as of a simulation
/// tick (trees fall only in a tick, so a frame between two ticks keeps the last one's).
#[derive(Debug, Default)]
pub struct Trees {
    side: u32,
    bits: Vec<u64>,
    tick: Option<(u32, usize)>,
}

impl Trees {
    /// Whether the trees were marked as of `tick`, in a world of `units` units (a world loaded
    /// since, at the same tick, has others).
    pub fn as_of(&self, tick: u32, units: usize) -> bool {
        self.tick == Some((tick, units))
    }

    /// Starts afresh for a map `side` tiles wide as of `tick`, keeping the storage.
    pub fn clear(&mut self, side: u32, tick: Option<(u32, usize)>) {
        self.tick = tick;
        assert!(side <= 1 << 12, "a map's side");
        self.side = side;
        self.bits.clear();
        self.bits.resize((side as usize * side as usize).div_ceil(64), 0);
        assert!(self.bits.iter().all(|b| *b == 0), "no trees yet");
    }

    /// Marks a tree on `tile`. Free of assertions, as [`cast`] and [`scattered`]: every tree
    /// and every unit drawn passes through them every frame (`clear` checks the storage).
    pub fn mark(&mut self, (x, y): (u32, u32)) {
        if x < self.side && y < self.side {
            let at = y as usize * self.side as usize + x as usize;
            self.bits[at / 64] |= 1 << (at % 64);
        }
    }

    /// Whether a tree stands on the tile `(x + dx, y + dy)`; none off the map.
    fn on(&self, (x, y): (u32, u32), (dx, dy): (i32, i32)) -> bool {
        let (Some(x), Some(y)) = (x.checked_add_signed(dx), y.checked_add_signed(dy)) else {
            return false;
        };
        if x >= self.side || y >= self.side {
            return false;
        }
        let at = y as usize * self.side as usize + x as usize;
        self.bits[at / 64] >> (at % 64) & 1 == 1
    }
}

/// What a unit of `class` on `tile` casts, if anything: units while they have hit points
/// (`alive`), trees unless `trees` stand on both diagonal neighbours.
pub fn cast(class: Option<&Class>, tile: (u32, u32), alive: bool, trees: &Trees) -> Option<Cast> {
    let class = class?;
    let picture = u32::try_from(class.picture?).ok()?;
    let casts = if class.plain {
        view::shadow::plain_casts(trees.on(tile, (-1, -1)), trees.on(tile, (1, 1)))
    } else {
        alive
    };
    casts.then_some(Cast { picture, size: class.size, plain: class.plain })
}

/// The scattered place and scale of a tree of `class` whose footprint's centre is
/// `centre`, by its unit `id`; a unit's own place and scale otherwise.
pub fn scattered(
    class: Option<&Class>,
    (centre, scale): ((f32, f32), f32),
    id: u32,
) -> ((f32, f32), f32) {
    let Some(class) = class.filter(|c| c.plain) else { return (centre, scale) };
    let placed = view::shadow::plain_place(corner(centre, class.tile_size), class.tile_size, id);
    (placed, view::shadow::plain_scale(scale, id))
}

/// The low corner of the `size`-tile footprint centred at `centre`, as the simulation places
/// footprints (`view::farm::corner`, without its checks: every tree asks it).
#[allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a tile of a map at most 512 wide"
)]
pub fn corner(centre: (f32, f32), size: u32) -> (u32, u32) {
    let low = |at: f32| (at - size as f32 * 0.5 + 0.5).max(0.0) as u32;
    (low(centre.0), low(centre.1))
}

/// The shadows of the units in `placed` within `reach` of the camera's target, into `into`:
/// the trees' first, then the units', each by picture (`DrawGroundShadows_00506c21`,
/// `_00506d14`, each over a list by texture).
pub fn shadows_of(
    map: &rts_engine::map::Map<'_>,
    placed: &[crate::scene::Placed],
    camera: &view::scene::Camera,
    into: &mut Vec<view::shadow::Shadow>,
) {
    into.clear();
    let reach = view::scene::WINDOW as f32 / 2.0;
    let turned = camera.object_yaw();
    for plain_pass in [true, false] {
        let first = into.len();
        for unit in placed {
            let Some(cast) = unit.shadow.filter(|c| c.plain == plain_pass) else { continue };
            let (dx, dy) = (unit.x - camera.target.0, unit.y - camera.target.1);
            if dx.abs() > reach || dy.abs() > reach {
                continue;
            }
            let ground = map.height_at(unit.x, unit.y).unwrap_or(0.0);
            let (yaw, width) = if cast.plain {
                (0.0, cast.size)
            } else {
                let r = unit.rotation;
                let own = || rts_engine::scalar::atan2(r[3], r[0]);
                let yaw = if unit.faces_camera { turned } else { own() };
                (yaw, view::shadow::unit_width(cast.size, 1.0, unit.lift))
            };
            let picture = cast.picture;
            let ground = [unit.x, unit.y, ground];
            // A unit's shadow is as opaque as the unit (`DrawGroundShadows_00506d14`).
            let opacity = unit.opacity;
            into.push(view::shadow::Shadow { ground, yaw, width, opacity, picture });
        }
        into[first..].sort_by_key(|s| s.picture);
    }
    assert!(into.len() <= placed.len(), "a shadow a unit at most");
    assert!(into.iter().all(|s| s.width.is_finite()), "widths");
}

#[cfg(test)]
mod tests {
    use crate::scene::{Frame, Models, Units, World};

    /// With the user's data present: Waterloo's classes cast their graphics' pictures, its
    /// placed units carry them (its woods' thick casting none), and a frame of player 5's town
    /// drawn with shadows is the frame without them darkened, never lightened, in some pixels.
    #[test]
    fn shadows_darken_waterloo_s_ground() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let scenario =
            root.join("game/campaigns/EETheBritish/scenarios/een1ve1s_the battle of waterloo.scn");
        if !scenario.exists() {
            return;
        }
        let path = scenario.to_str().unwrap();
        let units = Units::from_path(&root, path).unwrap();
        let casting = units.placed.iter().filter(|p| p.shadow.is_some()).count();
        eprintln!(
            "{} classes cast; {casting} of {} units",
            units.shadow_classes.len(),
            units.placed.len()
        );
        assert!(units.shadow_classes.len() > 300, "most classes cast");
        assert!(casting > 1000 && casting < units.placed.len(), "most units, not the thick");
        let mut world = World::load(&root, path).unwrap();
        let colours = world.colours.clone();
        let loaded = crate::scene::Textures::load(&root, &world);
        let levels = loaded.level_textures();
        let textures = loaded.textures(&levels);
        let sets = loaded.sets(&textures);
        let map = world.map().unwrap();
        let models = crate::scene::models_of(&units);
        let image_levels = crate::scene::image_level_textures(&units);
        let images = crate::scene::textures_of(&units, &image_levels);
        let shown = Models::of(&models, &images, Some(&units));
        let camera = view::scene::Camera::perspective((67.0, 153.0), 0.0, 0.8);
        let (width, height) = (320, 240);
        let draw = |shadows: bool| {
            let mut pixels = vec![0u32; (width * height) as usize];
            let mut frame = Frame::new(width, height);
            let looks = (&sets[..], Some(&Models { shadows, ..shown }));
            frame.draw(&map, (&colours, &[]), looks, &camera, (width, height), &mut pixels);
            pixels
        };
        let (with, without) = (draw(true), draw(false));
        // The running game's units, as player 5 sees them, cast theirs too.
        let bytes = std::fs::read(&scenario).unwrap();
        let mut simulation = crate::sim::Sim::load(&root, &bytes).unwrap();
        let game_world = simulation.world().unwrap();
        let mut live = Vec::new();
        crate::scene::live(
            &units,
            &game_world,
            (5, &mut crate::scene::Remembered::new(), 0),
            &mut live,
        );
        let live_casting = live.iter().filter(|p| p.shadow.is_some()).count();
        eprintln!("live: {live_casting} of {} cast", live.len());
        assert!(live_casting > 100, "the running game's units cast");
        let darker =
            |a: u32, b: u32| (0..3).all(|k| (a >> (8 * k)) & 0xff <= (b >> (8 * k)) & 0xff);
        let changed = with.iter().zip(&without).filter(|(a, b)| a != b).count();
        eprintln!("{changed} pixels shaded");
        assert!(changed > 100, "shadows show: {changed}");
        assert!(with.iter().zip(&without).all(|(a, b)| darker(*a, *b)), "only darkened");
    }

    use super::{Cast, Class, Trees, cast, corner, scattered};

    fn tree_class(plain: bool) -> Class {
        Class { picture: Some(3), size: 2.0, plain, tile_size: 1 }
    }

    /// Checks `Trees`: a tree marked on the map is found, one off the map is dropped, `clear`
    /// forgets them and records the tick, and a tile off any edge asks no tree
    /// (`FUN_00502200`'s per-tile test).
    #[test]
    fn trees_are_marked_by_tile_and_forgotten_by_clear() {
        let mut trees = Trees::default();
        trees.clear(8, Some((10, 99)));
        assert!(trees.as_of(10, 99));
        assert!(!trees.as_of(11, 99), "another tick");
        assert!(!trees.as_of(10, 98), "another world");
        trees.mark((2, 3));
        trees.mark((8, 3));
        trees.mark((3, 8));
        assert!(trees.on((2, 3), (0, 0)));
        assert!(trees.on((3, 3), (-1, 0)), "by offset");
        assert!(!trees.on((8, 3), (0, 0)), "off the map is no tree");
        assert!(!trees.on((0, 0), (-1, -1)), "before the edge");
        assert!(!trees.on((7, 7), (1, 1)), "past the edge");
        trees.clear(8, None);
        assert!(!trees.on((2, 3), (0, 0)), "forgotten");
        assert!(!trees.as_of(10, 99));
    }

    /// A tree casts unless trees stand on both diagonal neighbours (below-left and
    /// above-right); one tree alone leaves its shadow (`FUN_00501dff`).
    #[test]
    fn a_plain_object_in_a_woods_thick_casts_none() {
        let mut trees = Trees::default();
        trees.clear(16, None);
        let class = tree_class(true);
        let at = (5, 5);
        let cast_at = |trees: &Trees| cast(Some(&class), at, true, trees);
        assert_eq!(cast_at(&trees), Some(Cast { picture: 3, size: 2.0, plain: true }));
        trees.mark((4, 4));
        assert!(cast_at(&trees).is_some(), "one diagonal");
        trees.mark((6, 6));
        assert!(cast_at(&trees).is_none(), "both diagonals");
        let other_diagonal = {
            let mut t = Trees::default();
            t.clear(16, None);
            t.mark((4, 6));
            t.mark((6, 4));
            t
        };
        assert!(cast_at(&other_diagonal).is_some(), "the other diagonal pair does not count");
    }

    /// A unit (not a tree) casts while it has hit points whatever stands near, and a
    /// class with no picture, or no class, casts nothing.
    #[test]
    fn units_cast_while_alive_and_classes_without_pictures_none() {
        let mut trees = Trees::default();
        trees.clear(16, None);
        trees.mark((4, 4));
        trees.mark((6, 6));
        let unit = tree_class(false);
        assert!(cast(Some(&unit), (5, 5), true, &trees).is_some(), "trees do not matter");
        assert!(cast(Some(&unit), (5, 5), false, &trees).is_none(), "the dead cast none");
        let pictureless = Class { picture: None, ..unit };
        assert!(cast(Some(&pictureless), (5, 5), true, &trees).is_none());
        assert!(cast(None, (5, 5), true, &trees).is_none());
    }

    /// The footprint's low corner: the centre less half the size, rounded as the simulation
    /// places footprints, never below the map's corner.
    #[test]
    fn the_footprint_corner_follows_the_centre() {
        assert_eq!(corner((5.5, 3.5), 1), (5, 3));
        assert_eq!(corner((6.0, 4.0), 2), (5, 3));
        assert_eq!(corner((7.5, 7.5), 3), (6, 6));
        assert_eq!(corner((0.2, -3.0), 1), (0, 0), "clamped at the map's corner");
    }

    /// A tree is scattered by its unit id (a step of an eighth of its size in each
    /// direction, its scale grown by up to a quarter); a unit, or an unknown class, stands
    /// where it was put.
    #[test]
    fn plain_objects_scatter_by_id_and_units_do_not() {
        let plain = tree_class(true);
        let (place, scale) = scattered(Some(&plain), ((5.5, 3.5), 1.0), 4);
        // id 4: 4 % 3 = 1 and (4 / 3) % 3 = 1, the middle step in both directions.
        assert_eq!(place, (5.5, 3.5));
        assert_eq!(scale, 1.0 + 4.0 * 0.025);
        let (left, _) = scattered(Some(&plain), ((5.5, 3.5), 1.0), 3);
        assert!(left.0 < 5.5 && left.1 == 3.5, "id 3 steps back in x only: {left:?}");
        let (_, grown) = scattered(Some(&plain), ((5.5, 3.5), 2.0), 10);
        assert!((grown - 2.5).abs() < 1.0e-5, "10 steps of 0.025 is the largest: {grown}");
        let unit = tree_class(false);
        assert_eq!(scattered(Some(&unit), ((5.5, 3.5), 1.5), 7), ((5.5, 3.5), 1.5));
        assert_eq!(scattered(None, ((5.5, 3.5), 1.5), 7), ((5.5, 3.5), 1.5));
    }
}
