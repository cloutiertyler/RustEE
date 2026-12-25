//! The horses' breath in the cold (`EEE2DWinterBreath`, effect type 22, `notes/rendering.md`
//! 14): as a unit's idle animation starts over (`AdvanceAnimation` 0062462b's idle
//! pair, animations 7 and 8),
//! a unit of set 110 whose animation has `winter_breath` tags breathes record 86 (`0x56`) when
//! the time of day is outside 0.075 to 0.45 (`_DAT_0082c564`, `_DAT_008254d8`) or it stands on
//! snow (terrain class 5), and the person sees it. The world is only read.

use std::collections::BTreeMap;
use view::effects::{Effects, Spawn};

/// The record every breath is made with ("Horse Breath (units)").
const RECORD: u16 = 0x56;
/// The idle pair the original breathes on.
const IDLE: [u8; 2] = [7, 8];
/// The daylight in which nothing steams, off the snow.
const WARM: (f32, f32) = (0.075, 0.45);
/// The terrain class of snow.
const SNOW_CLASS: u8 = 5;
/// The units of the original's set that breathe (`UnitSetContains(object, 0x6e)`).
const BREATHING_SET: i32 = 0x6e;

/// Makes the breaths of this frame: `idle` keeps each idle breathing unit's animation and
/// frame, so a frame number that went back is the animation starting over.
pub fn feed(
    effects: &mut Effects<'_>,
    (library, spawned): (&crate::effects::Library, &mut u32),
    (world, player): (&game::world::World<'_>, u8),
    idle: &mut BTreeMap<u32, (u8, u16)>,
) {
    let kinds = library.kinds.as_slice();
    if kinds.len() <= usize::from(RECORD) {
        return;
    }
    let time = world.sun();
    let warm = WARM.0 < time && time < WARM.1;
    let mut kept = BTreeMap::new();
    for unit in world.living().filter(|u| !u.held) {
        if !IDLE.contains(&unit.animation) || !world.in_unit_set(BREATHING_SET, unit.class) {
            continue;
        }
        let before = idle.get(&unit.id).copied();
        kept.insert(unit.id, (unit.animation, unit.frame));
        let over = before.is_some_and(|(a, f)| a != unit.animation || unit.frame < f);
        if !over || !crate::effects::in_sight(world.map(), player, (unit.x, unit.y)) {
            continue;
        }
        let (tx, ty) = unit.tile();
        let snow = world.map().tile(tx, ty).is_some_and(|t| t.class == SNOW_CLASS);
        if warm && !snow {
            continue;
        }
        let mut points = [[0.0f32; 3]; view::tags::POINTS_MAX];
        let tag = view::tags::WINTER_BREATH;
        if crate::effects::tag_points(world, unit, tag, &mut points) == 0 {
            continue;
        }
        let Some(body) = world.body_of(unit) else { continue };
        // Forward and down (`(0, 1, −1)` through its transformation, without its place).
        let (from, to) = ([0.0; 3], [0.0, 1.0, -1.0]);
        let ends = [from, to].map(|p| view::tags::place(&body.transform, 1.0, p));
        let velocity = core::array::from_fn(|i| ends[1][i] - ends[0][i]);
        *spawned = spawned.wrapping_add(1);
        let seed = spawned.wrapping_mul(0x9e37_79b9);
        effects.spawn(kinds, Spawn { kind: RECORD, at: points[0], velocity, scale: 1.0, seed });
    }
    *idle = kept;
    assert!(idle.len() <= world.units().len(), "units of the table");
    assert!(time.is_finite(), "a time of day");
}
