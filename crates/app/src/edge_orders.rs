//! What the mouse can order at the edge of a round map. A map's tiles form a diamond in the
//! square grid, and NeoEE's simulation reads an order's tile without asking whether it exists
//! (a wall with an end past the edge crashes it at 00636e30), so the interface is what keeps
//! such an order out: `EEPointUnitOrTileXY` (0066322b) names the tile picked, or past the map
//! `EEMap::TileAtScreenPoint`'s (00511f4d), the nearest. These tests click all round a real
//! map's edge, on it and past it, and require every order's tile to be one of the map's.

use crate::panel::{Aim, aimed};
use crate::select::Selection;
use game::command::Action;
use game::world::World;
use platform::{Button, Event};
use view::scene::Camera;

/// The frame clicked in.
const SIZE: (u32, u32) = (320, 240);

/// The points an order names, each as the tile it falls in.
fn tiles(action: &Action) -> Vec<(u32, u32)> {
    let tile = |(x, y): (u16, u16)| (u32::from(x), u32::from(y));
    let point = |x: u32, y: u32| {
        let (x, y) = (f32::from_bits(x), f32::from_bits(y));
        assert!(x >= 0.0 && y >= 0.0, "a point of the grid: {x} {y}");
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "checked")]
        let at = (x as u32, y as u32);
        at
    };
    match *action {
        Action::GroupMove { x, y, .. } | Action::ClickPoint { x, y } => vec![point(x, y)],
        Action::SetRally { tile: at, .. }
        | Action::Build { tile: at, .. }
        | Action::Cast { tile: at, .. }
        | Action::AttackGround { tile: at, .. }
        | Action::AirportCommand { tile: at, .. } => vec![tile(at)],
        Action::Unload { x, y, .. } => vec![tile((x, y))],
        Action::Select { .. } | Action::Unselect { .. } => Vec::new(),
        ref other => panic!("an order this test does not expect: {other:?}"),
    }
}

/// Cameras looking at eight places round the map's edge, in the top-down view and in the
/// perspective one, near and far.
fn cameras(world: &World<'_>) -> Vec<Camera> {
    #[allow(clippy::cast_precision_loss, reason = "a map's side")]
    let side = world.map().side() as f32;
    let mut made = Vec::new();
    for step in 0u8..8 {
        let turn = f32::from(step) * core::f32::consts::FRAC_PI_4;
        let far = (side * (0.5 + turn.cos()), side * (0.5 + turn.sin()));
        let (x, y) = crate::scroll::on_map(world.map(), far);
        made.push(Camera::top_down((x, y, 0.0), 1.0));
        made.push(Camera::perspective((x, y), 0.0, 0.0));
        made.push(Camera::perspective((x, y), 0.0, 1.0));
    }
    assert_eq!(made.len(), 24, "three a place");
    made
}

/// Every aim of the command panel clicked on the ground, every building placed, a right click
/// with an army and with a building selected, and a minimap order, at each of a grid of pixels
/// in each view of the edge of Waterloo's map: each order names tiles of the map alone, and a
/// wall between any two clicks in a row crosses none that is missing. Clicks past the edge are
/// among them.
#[test]
fn no_click_at_a_round_maps_edge_orders_to_a_missing_tile() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let path =
        root.join("game/campaigns/EETheBritish/scenarios/een1ve1s_the battle of waterloo.scn");
    if !path.exists() || !root.join("game/data/db").exists() {
        eprintln!("no game data; skipping");
        return;
    }
    let mut simulation = crate::sim::Sim::from_path(&root, path.to_str().unwrap()).unwrap();
    let mut world = simulation.world().unwrap();
    // Seen all over, so that a building is refused for the edge and not for the dark.
    world.reveal_map();
    let on = |world: &World<'_>, (x, y): (u32, u32)| world.map().tile(x, y).is_some();
    let army = |u: &&game::units::Unit| u.alive && !u.held && u.owner > 0;
    let walks = |u: &&game::units::Unit| {
        world.class(u.class).is_some_and(|c| c.maximum_velocity > 0.0 && c.unit_class != 2)
    };
    let walker = *world.units().iter().filter(army).find(walks).expect("an army");
    let raises = |u: &&game::units::Unit| {
        world.kind(u.owner, u.class).unit_class == 2
            && crate::kinds::of_unit(&world, u.id) == crate::kinds::BUILDING
    };
    let building = world.units().iter().filter(army).find(raises).copied();
    let house = (1..200u16)
        .find(|c| world.class(*c).is_some_and(|k| k.unit_class == 2 && k.tile_size >= 2));
    let house = house.expect("a building's class");
    let (mut orders, mut past, mut placed, mut walls) = (0u32, 0u32, 0u32, 0u32);
    let mut last = None;
    let mut line = game::wall_lines::Line::EMPTY;
    for camera in cameras(&world) {
        for (x, y) in (0..=8).flat_map(|c| (0..=6).map(move |r| (c * 39 + 3, r * 39 + 3))) {
            let mut selection = Selection::new(walker.owner);
            let (tile, _) = selection.under(&world, &camera, SIZE, (x, y));
            let Some(at) = tile else { continue };
            assert!(on(&world, (at.0.into(), at.1.into())), "a tile under the cursor: {at:?}");
            let line_to = camera.projector(SIZE.0, SIZE.1);
            #[allow(clippy::cast_precision_loss, reason = "pixels")]
            let ray = crate::picker::cursor_line(&camera, &line_to, (x as f32, y as f32), SIZE);
            let missed = ray.and_then(|l| view::terrain_pick::pick(world.map(), &l, true));
            past += u32::from(missed.is_none());
            let unit = walker.id;
            for aim in [
                Aim::Rally { building: unit },
                Aim::Unload { transport: unit },
                Aim::AttackGround { unit },
                Aim::Cast { caster: unit, tech: 1, on_unit: false },
                Aim::AirportCommand { airport: unit, command: 0 },
            ] {
                let action = aimed(aim, tile, None).expect("an order on the ground");
                assert!(tiles(&action).iter().all(|t| on(&world, *t)), "{action:?}");
                orders += 1;
            }
            // A building goes only where every tile of its footprint may be built on.
            let ghost = crate::placement::ghost(&world, walker.owner, house, at, None);
            if let Some(ghost) = ghost.filter(|g| g.clear) {
                let (low, size) = (ghost.corner, u32::from(ghost.size));
                let foot = (0..size * size)
                    .map(|n| (u32::from(low.0) + n % size, u32::from(low.1) + n / size));
                assert!(foot.into_iter().all(|t| on(&world, t)), "{ghost:?}");
                placed += 1;
            }
            // A wall from the click before to this one.
            let end = (i32::from(at.0), i32::from(at.1));
            if let Some(start) = last.replace(end) {
                game::wall_lines::line_tiles(start, end, &mut line);
                let missing = line.tiles().iter().find(|t| {
                    let tile = u32::try_from(t.0).ok().zip(u32::try_from(t.1).ok());
                    !tile.is_some_and(|t| on(&world, t))
                });
                assert!(missing.is_none(), "a wall {start:?} to {end:?} over {missing:?}");
                walls += 1;
            }
            for selected in [Some(walker), building].into_iter().flatten() {
                selection.player = selected.owner;
                selection.selected = vec![selected.id];
                selection.outbox = Some(Vec::new());
                for event in [
                    Event::MouseDown { button: Button::Right, x, y },
                    Event::MouseUp { button: Button::Right, x, y },
                ] {
                    selection.handle(&event, &mut world, &camera, SIZE);
                }
                #[allow(clippy::cast_precision_loss, reason = "pixels as map points")]
                let far = (x as f32 * 3.0 - 200.0, y as f32 * 3.0 - 200.0);
                selection.order_to(&mut world, far);
                for action in selection.outbox.take().unwrap() {
                    // An order on a unit under the cursor names the unit, not a tile.
                    if matches!(action, Action::Attack { .. } | Action::Garrison { .. }) {
                        continue;
                    }
                    assert!(tiles(&action).iter().all(|t| on(&world, *t)), "{action:?}");
                    orders += 1;
                }
            }
        }
    }
    eprintln!("{orders} orders, {past} past the map, {placed} buildings clear, {walls} walls");
    assert!(building.is_some(), "a building to rally");
    assert!(past > 100 && placed > 0, "{past} clicks past the edge, {placed} buildings");
    assert!(orders > 5000 && walls > 1000, "{orders} orders, {walls} walls");
}
