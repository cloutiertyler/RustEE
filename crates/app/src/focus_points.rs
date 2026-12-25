//! The point of a unit the camera looks at (`CameraFocusPointOfUnit_0051d890`), for the period's
//! follow (`crate::camera_keys`) and the cinematic camera (`crate::shots`).
//!
//! A complex unit (one with a body, `+0x30`) gives a point of its graphic's model: the model's
//! centre point across (`GEModel+0xc8`, `+0xcc`) and, up, its class's share (stats `+0xf8`, 0.5
//! unless a trigger's attribute 41 changed it) of the height of its first frame's bounding box
//! (`GEModel+0x110`, `GEBoundingBox+0x1c`, the greatest z less the least), all times the class's
//! model scale (`body+0x174`), carried through the body's transformation (`+0x130`). A plain
//! unit gives its tile (its footprint's low corner, `+0x1c`, `+0x20`) plus half a tile, 0.3 above
//! the ground.

use game::units::Unit;
use game::world::World;
use std::collections::BTreeMap;

/// A `GEBoundingBox`'s height before any is loaded into it (its constructor's corners, 0 and 1),
/// which a legacy model that stores no box keeps **[likely]**.
const UNLOADED_HEIGHT: f32 = 1.0;

/// Each loaded class's model's centre across and its box's height, times the model scale.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FocusPoints {
    shapes: BTreeMap<u16, [f32; 3]>,
    /// The classes drawn facing the camera (class `+0x5fa`), which have no look of their own.
    facing_camera: std::collections::BTreeSet<u16>,
}

impl FocusPoints {
    /// The points of the models `units` loaded; none without units.
    pub fn load(units: Option<&crate::scene::Units>, models: &[model::Model<'_>]) -> FocusPoints {
        let Some(units) = units else { return FocusPoints::default() };
        let shape = |index: usize, scale: f32| {
            let found = models.get(index).filter(|m| m.frames > 0)?;
            let scale = if scale > 0.0 { scale } else { 1.0 };
            let height = found.bounds(0).map_or(UNLOADED_HEIGHT, |[low, high]| high[2] - low[2]);
            let centre = found.centre();
            let shape = [centre[0] * scale, centre[1] * scale, height.abs() * scale];
            shape.iter().all(|v| v.is_finite()).then_some(shape)
        };
        let shapes: BTreeMap<u16, [f32; 3]> = units
            .by_class
            .iter()
            .filter_map(|(class, (index, scale))| Some((*class, shape(*index, *scale)?)))
            .collect();
        assert!(shapes.len() <= units.by_class.len(), "a shape for a class at most");
        assert!(shapes.values().all(|s| s[2] >= 0.0), "heights of no negative size");
        FocusPoints { shapes, facing_camera: units.facing_camera.clone() }
    }

    /// Whether the camera can look along a unit of `class`: a complex unit's class that is not
    /// drawn facing the camera (`UnitViewOrientation_0051d95f`: a body, and `+0x5fa` clear).
    pub fn looks_out(&self, world: &World<'_>, class: u16) -> bool {
        let complex = world.class(class).is_some() && world.made_complex(class);
        let looks = complex && !self.facing_camera.contains(&class);
        assert!(!looks || complex, "a unit with a body");
        assert!(!looks || !self.facing_camera.contains(&class), "turned by itself");
        looks
    }

    /// The point in `unit`'s model the camera looks at, in tiles before the body's
    /// transformation; `None` for a class with no model loaded.
    pub fn within(&self, world: &World<'_>, unit: &Unit) -> Option<[f32; 3]> {
        let [x, y, height] = *self.shapes.get(&unit.class)?;
        let share = world.kind(unit.owner, unit.class).marker_height;
        assert!(share >= 0.0 && share.is_finite(), "a share of the height");
        let point = [x, y, share * height];
        assert!(point[2] >= 0.0, "above the model's feet");
        Some(point)
    }

    /// `unit`'s focus point in the world.
    pub fn of(&self, world: &World<'_>, unit: &Unit) -> [f32; 3] {
        let ground = |x: f32, y: f32| world.map().height_at(x, y).unwrap_or(0.0);
        let complex = world.class(unit.class).is_some() && world.made_complex(unit.class);
        let point = match self.within(world, unit).filter(|_| complex) {
            Some(within) => {
                let (turn, lift) = stance(world, unit);
                let carried = carried(&turn, within);
                let z = ground(unit.x, unit.y) + lift;
                [unit.x + carried[0], unit.y + carried[1], z + carried[2]]
            }
            None if complex => {
                let z = ground(unit.x, unit.y) + view::cinematic::FOCUS_HEIGHT;
                [unit.x, unit.y, z]
            }
            None => {
                let size = world.class(unit.class).map_or(1, |c| c.tile_size);
                let (x, y) = crate::shadows::corner((unit.x, unit.y), size);
                #[allow(clippy::cast_precision_loss, reason = "map tiles")]
                let (x, y) = (x as f32 + 0.5, y as f32 + 0.5);
                [x, y, ground(x, y) + view::cinematic::FOCUS_HEIGHT]
            }
        };
        assert!(point.iter().all(|v| v.is_finite()), "a point on numbers");
        point
    }
}

/// `point` turned by the rows of `turn`.
fn carried(turn: &[f32; 9], point: [f32; 3]) -> [f32; 3] {
    let moved: [f32; 3] =
        core::array::from_fn(|r| (0..3).map(|c| turn[r * 3 + c] * point[c]).sum::<f32>());
    assert!(turn.iter().all(|v| v.is_finite()), "a turn on numbers");
    assert!(moved.iter().all(|v| v.is_finite()), "a point on numbers");
    moved
}

/// How a unit stands: the rotation its model is drawn with (3 × 3, row by row) and how far above
/// the ground at its place. A flier is at its height, pitched and rolled as its step shows it
/// (`game::flight::shown_attitude`), a ship rocks with its hull's bob (`game::hull`) on the
/// water and not on the sea's floor, a submarine or a sea animal keeps its depth ([`afloat`]),
/// and a building stands a hundredth above the ground it levelled, as the original places it, so
/// its ground plate does not fight the terrain for the same depths.
pub fn stance(world: &World<'_>, unit: &Unit) -> ([f32; 9], f32) {
    let (sine, cosine) = unit.yaw.sin_cos();
    let level = [cosine, -sine, 0.0, sine, cosine, 0.0, 0.0, 0.0, 1.0];
    let Some(class) = world.class(unit.class) else { return (level, 0.0) };
    let lift = game::units::ground_lift(unit.class, class.unit_class, class.tile_size);
    let tilted = || {
        let (pitch, roll) = game::flight::shown_attitude(unit, class);
        game::flight::orientation(unit.yaw, pitch, roll)
    };
    let stance = if game::flight::flies(class.unit_class) {
        let height = unit.z - world.map().height_at(unit.x, unit.y).unwrap_or(0.0);
        (tilted(), if unit.alive { height.max(0.0) } else { height })
    } else if let Some(height) = afloat(world, unit) {
        (tilted(), height - world.map().height_at(unit.x, unit.y).unwrap_or(0.0))
    } else if !unit.alive && game::models::leans(class) == (false, false) {
        // A building tips back as it goes down (`game::death`).
        let tipped = game::flight::orientation(unit.yaw, world.collapse_pitch(unit), 0.0);
        (tipped, lift + crate::scene::sunk(world, unit))
    } else if let Some(axes) = unit.stands_by().filter(|_| unit.alive) {
        // A trigger's or a file's tilt that its class does not make (`game::file_axes`).
        (axes, lift)
    } else if game::models::leans(class) != (false, false) {
        // A gun, a tank or a rider leans with the ground it stands on (its transformation,
        // `World::land_tilt`), as `FillRenderRecord_00502622` copies it; a wreck keeps it as it sinks.
        let (pitch, roll) = world.land_tilt(unit);
        let sunk = if unit.alive { 0.0 } else { crate::scene::sunk(world, unit) };
        (game::flight::orientation(unit.yaw, pitch, roll), lift + sunk)
    } else {
        (level, lift)
    };
    assert!(stance.1.is_finite(), "a height");
    assert!(stance.1 >= 0.0 || !unit.alive || lift == 0.0, "only a body sinks");
    stance
}

/// The unit classes of the submarines and the sea animals (`EEUCSubmergedNaval`).
const SUBMERGED: [i32; 2] = [10, 27];

/// The height a unit of the water stands at, whatever the sea's floor under it; `None` for any
/// other. `FillRenderRecord_00502622` copies a complex unit's transformation whole: a ship is
/// made at height 0 (`EEUCNaval::InitializeUnit` 006064c7), its step and its bob hold it between
/// there and its class's bob under it (`game::hull`), and it sinks from there
/// (`game::sinking`); a submarine or a sea animal is at its own depth. A living ship the
/// simulation has not stepped yet still has its ground's height, and stands at 0.
pub fn afloat(world: &World<'_>, unit: &Unit) -> Option<f32> {
    let class = world.class(unit.class)?;
    let ship = game::physics::model(class.unit_class) == game::physics::Model::Naval;
    if !ship && !SUBMERGED.contains(&class.unit_class) {
        return None;
    }
    let unstepped = ship && unit.alive && !(-class.flight.bob.abs()..=0.0).contains(&unit.z);
    let height = if unstepped { 0.0 } else { unit.z };
    assert!(height.is_finite(), "a height");
    assert!(!ship || !unit.alive || height <= 0.0, "a ship floats");
    Some(height)
}

/// The height of the point a unit stands on: the water's for what floats ([`afloat`]), else the
/// ground's.
pub fn footing(world: &World<'_>, unit: &Unit) -> f32 {
    let ground = || world.map().height_at(unit.x, unit.y).unwrap_or(0.0);
    let height = afloat(world, unit).unwrap_or_else(ground);
    assert!(height.is_finite(), "a height");
    assert!(unit.x.is_finite() && unit.y.is_finite(), "a place");
    height
}

#[cfg(test)]
mod tests {
    use super::{FocusPoints, carried, stance};

    /// A quarter turn (yaw 90°, +y toward −x) carries a point ahead of the model to −x.
    #[test]
    fn a_point_turns_with_its_model() {
        let turn = [0.0, -1.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0];
        assert_eq!(carried(&turn, [0.0, 2.0, 0.5]), [-2.0, 0.0, 0.5]);
    }

    /// Over the user's "The Hundred Years War Begins": a ship is drawn on the water, at the
    /// height its hull's bob gives it and not on the sea's floor, before its first step and
    /// after some; one on the floor would show through the water drawn over it.
    #[test]
    fn a_ship_is_drawn_on_the_water() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let scenario = root.join(
            "game/campaigns/EETheBritish/scenarios/een1ve1s_the hundred years war begins.scn",
        );
        if !scenario.exists() || !root.join("game/data/db").exists() {
            eprintln!("no game data; skipping");
            return;
        }
        let mut simulation = crate::sim::Sim::from_path(&root, scenario.to_str().unwrap()).unwrap();
        let mut world = simulation.world().unwrap();
        for steps in [0u32, 20] {
            for _ in 0..steps {
                world.step();
            }
            let mut deep = 0;
            for unit in world.units().iter().filter(|u| u.alive && !u.held) {
                let Some(class) = world.class(unit.class) else { continue };
                if game::physics::model(class.unit_class) != game::physics::Model::Naval {
                    continue;
                }
                let floor = world.map().height_at(unit.x, unit.y).unwrap_or(0.0);
                let drawn = floor + stance(&world, unit).1;
                let bob = class.flight.bob.abs();
                assert!(drawn <= 1.0e-5 && drawn >= -bob - 1.0e-5, "{drawn} over {floor}");
                assert!((super::footing(&world, unit) - drawn).abs() < 1.0e-5, "picked there too");
                deep += u32::from(floor < -bob - 0.5);
            }
            assert!(deep > 4, "ships over deep water: {deep}");
        }
    }

    /// Over the user's Waterloo: a soldier's focus point is half its model's height above where
    /// it stands, turned with it; a tree's, a plain unit's, is its tile's centre 0.3 above the
    /// ground; and a class with no model falls back to 0.3 above the unit.
    #[test]
    fn the_point_is_half_way_up_the_model() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let scenario =
            root.join("game/campaigns/EETheBritish/scenarios/een1ve1s_the battle of waterloo.scn");
        if !scenario.exists() || !root.join("game/data/db").exists() {
            eprintln!("no game data; skipping");
            return;
        }
        let path = scenario.to_str().unwrap();
        let mut simulation = crate::sim::Sim::from_path(&root, path).unwrap();
        let world = simulation.world().unwrap();
        let living = |u: &&game::units::Unit| u.alive && u.hit_points > 0 && !u.held;
        let mut complex = world.units().iter().filter(living);
        let soldier = complex.find(|u| u.owner == 1 && world.made_complex(u.class)).unwrap();
        let shapes = [(soldier.class, [0.5, 0.0, 2.0])].into_iter().collect();
        let mut points = FocusPoints { shapes, ..FocusPoints::default() };
        let share = world.kind(1, soldier.class).marker_height;
        let (turn, lift) = stance(&world, soldier);
        let at = points.of(&world, soldier);
        let ground = world.map().height_at(soldier.x, soldier.y).unwrap_or(0.0);
        assert_eq!(at[2], ground + lift + (turn[8] * (share * 2.0)), "its share of the height");
        assert!((at[0] - (soldier.x + turn[0] * 0.5)).abs() < 1.0e-5, "turned with it");
        let bare = FocusPoints::default().of(&world, soldier);
        assert_eq!(bare, [soldier.x, soldier.y, ground + 0.3], "no model");
        // The camera looks along a soldier, but not along a class drawn facing the camera.
        assert!(points.looks_out(&world, soldier.class), "a soldier looks ahead");
        points.facing_camera.insert(soldier.class);
        assert!(!points.looks_out(&world, soldier.class), "a building does not");
        let mut plain = world.units().iter().filter(living);
        if let Some(tree) = plain.find(|u| !world.made_complex(u.class)) {
            let at = points.of(&world, tree);
            assert_eq!((at[0].fract(), at[1].fract()), (0.5, 0.5), "a tile's centre");
            assert!(!points.looks_out(&world, tree.class), "a tree has no look");
        }
    }
}
