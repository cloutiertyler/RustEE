//! The ghosts of a wall being drawn and of a gate being placed, stood as their pieces will be
//! once built: each on its piece's animation with that animation's own model
//! (`scene::Units::animated`), its first frame and its turn. `EEGhostUnit::SetWallPiece`
//! (005f4db7) gives a ghost its graphic's animation and first frame, from `EEShapeWall`
//! (0063842b) for a wall's shape and from the gate's orientation for a gate's parts.

use crate::scene::{self, Placed, Units};
use game::world::World;

/// The ghosts of a wall of `class` for `owner` on `tiles` (`World::wall_ghost_pieces`), one a
/// tile in order, into `live`; none for a class with no model. Returns how many were added.
pub fn wall(
    world: &World<'_>,
    units: &Units,
    (owner, class): (u8, u16),
    tiles: &[(i32, i32)],
    live: &mut Vec<Placed>,
) -> usize {
    let Some((model, stood)) = standing(world, units, (owner, class)) else { return 0 };
    let mut pieces = vec![(0u8, 0u16, None); tiles.len()];
    let shaped = world.wall_ghost_pieces(class, tiles, &mut pieces);
    assert_eq!(shaped, tiles.len(), "a piece a tile");
    let count = live.len();
    for ((x, y), (animation, frame, yaw)) in tiles.iter().zip(pieces) {
        #[allow(clippy::cast_precision_loss, reason = "a tile of the map")]
        let (x, y) = (*x as f32 + 0.5, *y as f32 + 0.5);
        live.push(Placed {
            model: units.animated(model, animation),
            x,
            y,
            rotation: view::model::yaw_rotation(yaw.unwrap_or(0.0)),
            frame: u32::from(frame),
            ..stood
        });
    }
    assert_eq!(live.len(), count + tiles.len(), "a ghost a tile");
    tiles.len()
}

/// The three ghosts of a gate of `class` for `owner` centred on `tile` in `orientation`, 1 to 4
/// (`game::chains::gate_ghost`): the posts of parts 0 and 4 and the door of part 2, into `live`.
/// Returns how many were added: none for a class with no model or off the map.
pub fn gate(
    world: &World<'_>,
    units: &Units,
    (owner, class): (u8, u16),
    (tile, orientation): ((u16, u16), u8),
    live: &mut Vec<Placed>,
) -> usize {
    let Some((model, stood)) = standing(world, units, (owner, class)) else { return 0 };
    let Some(ghost) = game::chains::gate_ghost(tile, orientation) else { return 0 };
    let count = live.len();
    for (part, ((x, y), yaw)) in ghost.into_iter().enumerate() {
        // Its graphic's animation, as `FUN_006029ef` gives the built parts theirs.
        let look = game::chains::gate_look(part != 1, orientation);
        let start = world.class(class).map_or(0, |c| c.animations[usize::from(look)].start);
        live.push(Placed {
            model: units.animated(model, look),
            x,
            y,
            rotation: view::model::yaw_rotation(yaw),
            frame: u32::from(start),
            ..stood
        });
    }
    assert_eq!(live.len(), count + 3, "three ghosts");
    assert!((1..=4).contains(&orientation), "an orientation of the four");
    3
}

/// The graphic's own model a ghost of `class` for `owner` draws with (the one the owner's epoch
/// gives the class, as the placed pieces are drawn), and the ghost itself before it is posed.
fn standing(
    world: &World<'_>,
    units: &Units,
    (owner, class): (u8, u16),
) -> Option<(usize, Placed)> {
    let &(model, scale) = units.by_class.get(&class)?;
    let model = scene::current_model(units, world, (owner, class)).unwrap_or(model);
    let lift = world
        .class(class)
        .map_or(0.0, |c| game::units::ground_lift(class, c.unit_class, c.tile_size));
    assert!(model < units.files.len(), "a loaded model");
    assert!(lift.is_finite(), "a height above the ground");
    let ghost = Placed {
        model,
        x: 0.0,
        y: 0.0,
        scale,
        owner,
        rotation: view::model::yaw_rotation(0.0),
        frame: 0,
        lift,
        faces_camera: units.facing_camera.contains(&class),
        modelless: scene::hides_model(units, world, (owner, class)),
        shadow: None,
        opacity: 1.0,
        gauge: None,
        sway: None,
        height: 1.0,
        tween: None,
        unit: 0,
        tint: None,
        parts: 0,
        dim: false,
        building: false,
    };
    Some((model, ghost))
}

#[cfg(test)]
pub(crate) mod tests {
    use crate::scene::{self, Placed, Units};

    /// The four ways a wall runs, each as the step from its start to its end.
    pub(crate) const WAYS: [(i32, i32); 4] = [(6, 0), (0, 6), (6, 6), (6, -6)];
    const SIZE: (u32, u32) = (320, 240);

    /// `placed` drawn in software over `map` from above, with nothing but their models: no
    /// shadow, gauge, sway or translucency.
    pub(crate) fn picture(
        map: &rts_engine::map::Map<'_>,
        units: &Units,
        placed: &[Placed],
        at: (f32, f32),
    ) -> Vec<u32> {
        let plain: Vec<Placed> = placed
            .iter()
            .map(|p| Placed {
                shadow: None,
                gauge: None,
                sway: None,
                opacity: 1.0,
                parts: 0,
                unit: 0,
                tween: None,
                ..*p
            })
            .collect();
        let models = scene::models_of(units);
        let levels = scene::image_level_textures(units);
        let images = scene::textures_of(units, &levels);
        let shown =
            scene::Models { placed: &plain, ..scene::Models::of(&models, &images, Some(units)) };
        let camera = view::scene::Camera::top_down((at.0, at.1, 0.0), 1.0);
        let mut pixels = vec![0u32; (SIZE.0 * SIZE.1) as usize];
        let mut frame = scene::Frame::new(SIZE.0, SIZE.1);
        frame.draw(map, (&[], &[]), (&[], Some(&shown)), &camera, SIZE, &mut pixels);
        pixels
    }

    /// Asserts `ghosts` and the pieces built, `built`, are the same models on the same frames,
    /// turns and places, and the same picture; and that the class's own model on every one of
    /// them, `base`, is not. A gate's three (a wall here is longer) turn alike at the posts alone:
    /// the ghost's door faces north (`CreateGatePlacementGhosts_005f47f4` is passed 0 and
    /// `FUN_006029ef` turns no door), where the door built keeps the turn of the piece it
    /// replaces (`ReplaceUnitWithClass_0062f192`).
    pub(crate) fn assert_same(
        map: &rts_engine::map::Map<'_>,
        (units, base): (&Units, usize),
        (ghosts, built): (&[Placed], &[Placed]),
        what: &str,
    ) {
        assert_eq!(ghosts.len(), built.len(), "{what}: one each");
        let gate = ghosts.len() == 3;
        for (at, (ghost, piece)) in ghosts.iter().zip(built).enumerate() {
            assert_eq!((ghost.x, ghost.y), (piece.x, piece.y), "{what}: the place");
            assert_eq!(ghost.model, piece.model, "{what}: the model at {}, {}", piece.x, piece.y);
            assert_eq!(ghost.frame, piece.frame, "{what}: the frame");
            let apart = |(a, b): (&f32, &f32)| (a - b).abs();
            let turned = ghost.rotation.iter().zip(&piece.rotation).map(apart).fold(0.0, f32::max);
            assert!(turned < 1.0e-4 || (gate && at == 1), "{what}: the turn of {at}");
        }
        let middle = ghosts[ghosts.len() / 2];
        let at = (middle.x, middle.y);
        // The turns may differ in their last bits, so the ghosts are drawn on the pieces' turns.
        let stood: Vec<Placed> = ghosts
            .iter()
            .zip(built)
            .map(|(g, p)| Placed { rotation: p.rotation, lift: p.lift, ..*g })
            .collect();
        let shown = picture(map, units, &stood, at);
        assert!(shown == picture(map, units, built, at), "{what}: one picture");
        let plain: Vec<Placed> = built.iter().map(|p| Placed { model: base, ..*p }).collect();
        assert!(shown != picture(map, units, &plain, at), "{what}: not the class's own model");
    }

    /// The user's wall and gate classes, each gate with the wall it goes over.
    fn gates_and_walls(world: &game::world::World<'_>) -> Vec<(u16, u16)> {
        let gate = |class: &u16| {
            world
                .class(*class)
                .is_some_and(|c| c.present && c.unit_class == game::behavior::gates::GATE_CLASS)
        };
        let classes = (0..1024u16).filter(gate);
        classes.filter_map(|g| Some((g, world.gate_wall(world.kind(1, g).tech_id)?))).collect()
    }

    /// On a flat map of the user's rules, the ghosts of every wall some gate goes over, run each
    /// of the four ways, and of every gate over each, are drawn as the wall and gate built there
    /// are: the same models, frames, turns and picture. Skipped without the user's files.
    #[test]
    fn wall_and_gate_ghosts_are_drawn_as_the_built_ones() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        if !root.join("game/data/db").exists() {
            eprintln!("no game data; skipping");
            return;
        }
        let path = crate::gallery::flat_map(66).unwrap();
        let mut gates = 0;
        let kinds = {
            let mut simulation = crate::sim::Sim::from_path(&root, &path).unwrap();
            let world = simulation.world().unwrap();
            gates_and_walls(&world)
        };
        assert!(!kinds.is_empty(), "gates over walls");
        let classes: Vec<u16> = kinds.iter().flat_map(|(g, w)| [*g, *w]).collect();
        let units = Units::from_path_with(&root, &path, &classes).unwrap();
        for (gate, wall) in kinds {
            let mut simulation = crate::sim::Sim::from_path(&root, &path).unwrap();
            let mut world = simulation.world().unwrap();
            for (way, at) in WAYS.into_iter().zip([(40, 60), (60, 40), (60, 60), (75, 75)]) {
                let (start, end) = (at, (at.0 + way.0, at.1 + way.1));
                let mut line = Box::new(game::wall_lines::Line::EMPTY);
                game::wall_lines::line_tiles(start, end, &mut line);
                let what = format!("wall {wall}, gate {gate}, way {way:?}");
                let mut ghosts = Vec::new();
                super::wall(&world, &units, (1, wall), line.tiles(), &mut ghosts);
                let mut built = Box::new(game::wall_lines::Built::EMPTY);
                world.build_wall((1, wall), (start, end), &mut built).unwrap();
                assert_eq!(built.made().len(), ghosts.len(), "{what}: all of it built");
                let pieces = standing(&world, &units, built.made());
                let base = units.by_class[&wall].0;
                assert_same(world.map(), (&units, base), (&ghosts, &pieces), &what);

                let middle = line.tiles()[line.tiles().len() / 2];
                let tile = (u16::try_from(middle.0).unwrap(), u16::try_from(middle.1).unwrap());
                let mut marks = vec![game::chains::GateMark::default(); world.units().len()];
                let count = world.mark_gate_pieces(1, wall, &mut marks);
                let orientation = world
                    .gate_mark_at(tile, &marks[..count])
                    .unwrap_or_else(|| panic!("{what}: fits {:?}", &marks[..count]));
                let mut ghosts = Vec::new();
                super::gate(&world, &units, (1, gate), (tile, orientation), &mut ghosts);
                let parts = world.build_gate(1, gate, middle, orientation).unwrap();
                let pieces = standing(&world, &units, &[parts[0], parts[2], parts[4]]);
                let base = units.by_class[&gate].0;
                assert_same(world.map(), (&units, base), (&ghosts, &pieces), &what);
                gates += 1;
            }
        }
        eprintln!("{gates} gates compared");
        assert!(gates >= 8, "each way, for more than one gate");
        std::fs::remove_file(path).unwrap();
    }

    /// The units `ids` of `world` as the game draws them for their owner, in that order.
    pub(crate) fn standing(
        world: &game::world::World<'_>,
        units: &Units,
        ids: &[u32],
    ) -> Vec<Placed> {
        let mut all = Vec::new();
        scene::live(units, world, (1, &scene::Remembered::default(), 0), &mut all);
        let found = |id: &u32| *all.iter().find(|p| p.unit == *id).expect("drawn");
        ids.iter().map(found).collect()
    }
}
