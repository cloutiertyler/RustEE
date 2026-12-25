//! Where Time Warp's graphics stand (`notes/calamities.md` 4.9, 10): its `PlayEffect`
//! (004acb8a) makes the class's second graphic ("out", `+0x2c`) or third ("in", `+0x30`) at the
//! point its callers hand it, keeps it as the instance's `+0x74`, and plays the class's second
//! sound (`+0x3c`, record 0xd8). Both callers hand the unit's position lifted by its height
//! (`FUN_005ec90c` with 1) and 0.2 (`DAT_008254ec`, read from the user's `Empire Earth.exe`):
//! `Update` (004ad00d) as the unit's first graphic ends, and `TimeWarpPutBack_004acc75` where it
//! comes down. The world is only read.

/// What `PlayEffect`'s callers add above the unit's height (`DAT_008254ec`).
const ABOVE: f32 = 0.2;
const _: () = assert!(ABOVE > 0.0, "above the unit");

/// `unit`'s height (`FUN_005ec90c` with 1): the top of its model's bounding box at its frame
/// (the box's greatest corner, `GEModel + 0x110 + 0x0c + frame × 0x24`) turned by its
/// orientation (`GETransformation::Apply` of a vector), times its class's model scale (stats
/// `+0x98`), and, while it is unfinished (`+0x340` clear), times its share of hit points. 0
/// without a body or a box.
pub fn unit_height(world: &game::world::World<'_>, unit: &game::units::Unit) -> f32 {
    let frame = world.body_of(unit).map_or(0, |body| body.frame);
    height_at(world, unit, frame)
}

/// `unit`'s height (`FUN_005ec90c`) with its model at `frame`: with 0 for its argument the
/// original reads the box of the first frame.
pub fn height_at(world: &game::world::World<'_>, unit: &game::units::Unit, frame: u32) -> f32 {
    let Some(body) = world.body_of(unit) else { return 0.0 };
    let Some([_, top]) = body.model.bounds(frame) else { return 0.0 };
    let rows = &body.transform;
    let turned = rows[8] * top[0] + rows[9] * top[1] + rows[10] * top[2];
    let mut height = turned * body.scale;
    if unit.foundation {
        let maximum = world.kind(unit.owner, unit.class).hit_points.max(1);
        #[allow(clippy::cast_precision_loss, reason = "hit points")]
        let share = unit.hit_points as f32 / maximum as f32;
        height *= share;
    }
    assert!(height.is_finite(), "a height");
    assert!(body.scale.is_finite(), "a scale");
    height
}

/// Where `PlayEffect` makes a graphic for `unit`: its position, lifted by its height and 0.2.
pub fn warp_point(world: &game::world::World<'_>, unit: &game::units::Unit) -> [f32; 3] {
    let height = unit_height(world, unit);
    let point = [unit.x, unit.y, unit.z + height + ABOVE];
    assert!(point.iter().all(|v| v.is_finite()), "a point");
    assert!(point[2] >= unit.z + height, "above the unit's top");
    point
}
