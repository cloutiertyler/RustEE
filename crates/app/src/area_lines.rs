//! The area effect's outline for the person's selection (`view::area_lines`,
//! `EESelectedGroup::RebuildOutline_005f969d`): the first selected finished building whose
//! class carries an area effect gives the reach, and every finished unit of its class the
//! person owns a square of it. The original rebuilds the outline when the selection or its
//! buildings change; the port makes it again each frame from the world as it stands, which
//! gives the same outline **[port]**.

use view::area_lines::{Segment, Square, outline, square};

/// The class `RebuildOutline_005f969d` passes over (`class+0x4b8 != 0x42`).
const PASSED_CLASS: u16 = 0x42;
/// The buildings' unit class (`class+0x4b4`).
const BUILDINGS: i32 = 2;
/// The most squares and segments an outline keeps **[port: the original's vectors grow]**.
pub const SQUARES_MAX: usize = 512;
pub const SEGMENTS_MAX: usize = 8192;

/// The reach of the first selected unit that shows an outline, and its class: a finished
/// building not of class 0x42 with an area effect, its first set slot's template's radius
/// times its stats' scale, multiplied on the x87 and stored as a float.
fn reach(
    world: &game::world::World<'_>,
    selected: &[u32],
    templates: &[game::effects::Area],
) -> Option<(u16, f32)> {
    for id in selected {
        let Some(unit) = world.unit(*id).filter(|u| u.alive) else { continue };
        let class = world.kind(unit.owner, unit.class);
        if class.unit_class != BUILDINGS || unit.foundation || unit.class == PASSED_CLASS {
            continue;
        }
        // The first slot set (the stats keep 0 for none) **[likely: a slot of −1 is none]**.
        let Some(slot) = class.area_effects.into_iter().find(|s| *s > 0) else { continue };
        let template = usize::try_from(slot).ok().and_then(|s| templates.get(s))?;
        #[allow(clippy::cast_possible_truncation, reason = "the x87's product stored as a float")]
        let reach = (f64::from(template.radius) * f64::from(class.reach.0)) as f32;
        assert!(reach.is_finite(), "a reach");
        return Some((unit.class, reach.max(0.0)));
    }
    None
}

/// The outline for player `player`'s selection `selected` in `world`, the area templates by id
/// `templates`: empty when no selected unit shows one.
pub fn of(
    world: &game::world::World<'_>,
    (player, selected): (u8, &[u32]),
    templates: &[game::effects::Area],
) -> Vec<Segment> {
    let Some((class, reach)) = reach(world, selected, templates) else { return Vec::new() };
    let squares: Vec<Square> = world
        .units()
        .iter()
        .filter(|u| u.alive && u.owner == player && u.class == class && !u.foundation)
        .take(SQUARES_MAX)
        .map(|u| square((u.x, u.y), reach))
        .collect();
    let mut segments = vec![[(0, 0); 2]; SEGMENTS_MAX];
    let count = outline(&squares, &mut segments);
    segments.truncate(count);
    assert!(segments.iter().all(|[a, b]| a.0.abs_diff(b.0) + a.1.abs_diff(b.1) == 1), "unit steps");
    assert!(segments.len() <= SEGMENTS_MAX, "bounded");
    segments
}

/// The area effect templates by id (`dbareaeffect`, as the simulation loads them); none
/// without the user's files.
pub fn templates(root: &std::path::Path) -> Vec<game::effects::Area> {
    let path = root.join("game/data/db/dbareaeffect.dat");
    let Ok(bytes) = std::fs::read(&path) else { return Vec::new() };
    let mut areas = vec![game::effects::Area::default(); 256];
    if game::effects::load_areas(&bytes, &mut areas).is_err() {
        return Vec::new();
    }
    assert!(areas.iter().all(|a| a.radius >= 0.0), "reaches are not negative");
    assert_eq!(areas.len(), 256, "templates by id");
    areas
}
