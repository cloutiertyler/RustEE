//! The unit under the cursor as the original's picker finds it (`FUN_0050ec37`,
//! `notes/interface.md` 7.2): the cursor's ray against the listed units' models in two passes,
//! then a choice by depth and by each unit's pick priority (`FUN_0050e34b`).
//!
//! 1. **The box pass.** Each listed unit, from the last to the first, whose model's box
//!    (`GEPhysicalModel::Intersects` at detail 1) meets the ray with its scale times 0.9 for a
//!    unit of priority 2 (wood) and 1.2 for any other (`_DAT_0082c4ac`, `_DAT_0082c4a8`), joins
//!    the hits.
//! 2. **The triangle pass.** Each hit is tested again at detail 2, its triangles, with a wood
//!    unit's scale times 0.9 and any other's as it is. A triangle hit keeps its depth (the share
//!    of the ray). A miss is a box hit only, kept unless its model spans more than 0.17 of the
//!    screen's width (`GERasterizer::GetPixelSize` over the width, `_DAT_0082c4a0`) or it is
//!    wood.
//! 3. **The choice.** Among the triangle hits, and apart among the box hits, from the last to
//!    the first, a candidate takes the place of the best so far when it is nearer by more than
//!    the tolerance (3 world units of the ray, `_DAT_0082c494` over the far and near planes'
//!    distance), or within it when its priority is higher, or the same and it is nearer. The
//!    triangle hit wins, unless the person has a selection and the box hit's priority is
//!    higher. The unit picked is the outermost of its chain (`+0x1cc`).
//!
//! The priority (`FUN_0050e34b`, its second argument the caller's flag, which the selection's
//! citizens raise): a simple unit, a dead one or nature's by its resource type, 2 for wood
//! (3), 3 for stone, gold and iron (4 to 6), else 0; a unit of family 0x2e 6; a building or a
//! wall piece 1; the person's own or one whose owner the person is not at war with 4; any other
//! 6. With the flag, a unit that is no citizen, of resource type 2 to 6 and with an amount left,
//! is 5.
//!
//! The model's size on screen is `GERasterizer::GetPixelSize` (lle 10035449) as the viewport
//! gives it ([`Projector::pixel_size`]), over the screen's width (`DAT_009193fc`, which is the
//! frame's width here), and the ray runs from the near plane to the far one, a hit counting only
//! on it (see [`ray_of`]).
//!
//! The port **[port]**: the listed units are those that stand on the map ([`stands`]: the
//! living, and what still holds a resource without hit points) that the picker lists
//! (`AddUnitToPickList_0050f6e2`'s class filter, `kinds::pickable`) and the caller wants, from
//! the last of the frame's filing order to the first ([`drawn_order`]: tile rows from the lowest
//! `y`, each from the lowest `x`, a tile's objects newest listed first), near the frame; the
//! visible rows' own bounds and culling are not reproduced **[port]**. A unit drawn fainter than 0.35 (`_DAT_0082c498`, the
//! record's opacity `+0xfc`, or `+0x24` for a plain object's) is not listed: the port takes the
//! opacity of a cloaked unit and of a body (`scene::drawn_opacity`) and a building's fade at the
//! camera's front plane (`near_fade`); see-through trees, drawn at exactly 0.35, stay listed.

use game::units::Unit;
use game::world::World;
use view::scene::{Camera, Lens, Projector};

/// The least opacity a listed unit is drawn at (`_DAT_0082c498`, 0.35, read from the bytes).
const OPACITY_LEAST: f32 = 0.35;
const _: () = assert!(
    OPACITY_LEAST.to_bits() == crate::see_through::OPACITY.to_bits(),
    "see-through stays listed"
);

/// The scale of a wood unit's model in both passes (`_DAT_0082c4ac`).
const WOOD_SCALE: f32 = 0.9;
/// The scale of any other model in the box pass (`_DAT_0082c4a8`).
const BOX_SCALE: f32 = 1.2;
/// The share of the screen's width past which a model missed by its triangles is no pick
/// (`_DAT_0082c4a0`).
const WIDE_SHARE: f32 = 0.17;
/// The depth tolerance, in world units (`_DAT_0082c494`).
const TOLERANCE: f32 = 3.0;
/// The priority of wood (`FUN_0050e34b`).
const WOOD: u8 = 2;
/// How far from the frame, in pixels, a unit's place may project and still be tested: a model
/// stands over its feet, a tall one well above them.
const MARGIN_PIXELS: f32 = 400.0;
/// The family whose units are always 6 (`class+0x4c4` 0x2e).
const FAMILY_SIX: i32 = 0x2e;
/// The Farm, whose remains no click takes (`class+0x4b8` 0x2a, 0055b2e2).
const FARM: u16 = 0x2a;
/// The citizens' unit classes (`class+0x4b4`).
const CITIZEN_CLASSES: [i32; 2] = [6, 22];

/// Who picks: the person's player, whether the picker's flag is up (the selection holds
/// citizens, for a right click), whether the person has a selection, and whether F5's
/// see-through mode is on (the picker's `+0x2ac`, which `FUN_0050f663` copies from
/// `DAT_00919448` each frame).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Person {
    pub player: u8,
    pub resources: bool,
    pub selecting: bool,
    pub see_through: bool,
}

/// One unit the box pass hit.
#[derive(Clone, Copy, Debug)]
struct Hit {
    id: u32,
    /// Its priority with the caller's flag (the hit's `+4`).
    priority: u8,
    /// Its depth, a share of the ray (`+0`): where the box met it, or its triangles when they
    /// did.
    depth: f32,
    /// Whether its triangles met the ray (`+0x10`).
    lined: bool,
}

/// Whether `unit` holds a resource though it has no hit points: a tree, a mine or a patch once
/// its gatherers have struck it to none, which stands as it did (`World::felled`), or an
/// animal's body. The original lists whatever it draws (`AddUnitToPickList_0050f6e2` asks for no
/// hit points), views one of these while its amount (`+0x40`) is at least 1 and it is not the
/// Farm (`EEPlayer::SelectUnit` 0055b2e2), and has citizens gather it (00403cf1,
/// `CanGatherTarget_00616255`).
pub fn remains(world: &World<'_>, unit: &Unit) -> bool {
    if unit.alive || unit.deleted || unit.amount < 1 || unit.class == FARM {
        return false;
    }
    let resource = world.class(unit.class).is_some_and(|c| c.resource_type != 0);
    let remains = resource && (unit.corpse > 0 || world.felled(unit));
    assert!(!remains || unit.hit_points < 1, "nothing left but its resource");
    assert!(!remains || !unit.alive, "the living are no remains");
    remains
}

/// Whether the cursor may find `unit`: it is on the map, and alive or [`remains`]. A body that
/// holds nothing is passed over, where the original's picker takes it and the click then
/// selects nothing or walks there **[port]**.
pub fn stands(world: &World<'_>, unit: &Unit) -> bool {
    let stands = !unit.held && (unit.alive || remains(world, unit));
    assert!(!stands || !unit.held, "on the map");
    assert!(!stands || unit.alive || unit.amount > 0, "a body holds something");
    stands
}

/// The unit under pixel `at`, among the standing listed units `wanted` keeps
/// (`FUN_0050ec37`, the module's notes); `None` when the ray picks none.
pub fn under(
    world: &World<'_>,
    (camera, size): (&Camera, (u32, u32)),
    at: (i32, i32),
    person: Person,
    wanted: impl Fn(&Unit) -> bool,
) -> Option<u32> {
    #[allow(clippy::cast_precision_loss, reason = "pixels")]
    let (ax, ay) = (at.0 as f32 + 0.5, at.1 as f32 + 0.5);
    let projector = camera.projector(size.0, size.1);
    let (ray, tolerance) = ray_of(camera, &projector, (ax, ay), size)?;
    let (mut lined, mut boxed): (Option<Hit>, Option<Hit>) = (None, None);
    let listed = drawn_order(world, |u| stands(world, u) && wanted(u));
    for unit in listed.iter().rev().filter_map(|slot| world.units().get(*slot as usize)) {
        // A model drawn fainter than this is not listed (`AddUnitToPickList_0050f6e2` with the
        // record's opacity, `ComputeObjectDrawOpacity_005044d7`): an enemy's cloaked unit until
        // its own fade passes about 0.83.
        let opacity = crate::scene::drawn_opacity(world, person.player, unit);
        if opacity.min(near_fade(world, (camera, &projector), unit)) < OPACITY_LEAST {
            continue;
        }
        if !near_frame(world, &projector, unit, size) {
            continue;
        }
        let Some(hit) = tested(world, &projector, (unit, person), ray) else { continue };
        let best = if hit.lined { &mut lined } else { &mut boxed };
        if replaces(hit, *best, (tolerance, person.see_through)) {
            *best = Some(hit);
        }
    }
    let chosen = match (lined, boxed) {
        (Some(l), Some(b)) if person.selecting && l.priority < b.priority => Some(b),
        (Some(l), _) => Some(l),
        (None, b) => b,
    };
    let picked = chosen.map(|hit| world.outermost(hit.id));
    assert!(lined.is_none_or(|l| l.lined), "the triangle hits");
    assert!(boxed.is_none_or(|b| !b.lined), "the box hits");
    picked
}

/// The slots of the units `keep` keeps in the order the frame files them, which the picker and
/// the box walk from the last (`BuildObjectRenderQueues_00503b83` filling the pick list through
/// `AddUnitToPickList_0050f6e2`): by the tile each is anchored on, row by row from the lowest
/// `y` and along a row from the lowest `x`, and on a tile newest listed first
/// (`World::tile_listing`); a unit on no tile is in no frame.
pub fn drawn_order(world: &World<'_>, keep: impl Fn(&Unit) -> bool) -> Vec<u32> {
    let units = world.units();
    let mut keyed: Vec<(u32, u32, u32)> = units
        .iter()
        .enumerate()
        .filter(|(_, u)| keep(u))
        .filter_map(|(slot, u)| {
            let (tile, stamp) = world.tile_listing(u)?;
            Some((tile, u32::MAX - stamp, u32::try_from(slot).ok()?))
        })
        .collect();
    keyed.sort_unstable();
    let order: Vec<u32> = keyed.iter().map(|k| k.2).collect();
    assert!(order.len() <= units.len(), "a unit once at most");
    assert!(order.iter().all(|slot| (*slot as usize) < units.len()), "slots of the table");
    order
}

/// The two passes on one unit: `None` when its box misses, or when its triangles miss and
/// it is wood or wide on screen.
fn tested(
    world: &World<'_>,
    projector: &Projector,
    (unit, person): (&Unit, Person),
    ray: [[f32; 3]; 2],
) -> Option<Hit> {
    let kind = priority(world, unit, person.player, false);
    let wood = kind == WOOD;
    let box_scale = if wood { WOOD_SCALE } else { BOX_SCALE };
    let boxed = world.line_hit_at(unit.id, (ray[0], ray[1]), 1, box_scale)?;
    let line_scale = if wood { WOOD_SCALE } else { 1.0 };
    let lined = world.line_hit_at(unit.id, (ray[0], ray[1]), 2, line_scale);
    if lined.is_none() {
        // The original multiplies by the width's reciprocal (`local_34`).
        #[allow(clippy::cast_precision_loss, reason = "pixels")]
        let share = 1.0 / projector.size().0 as f32;
        let wide = pixel_size(world, projector, unit) * share > WIDE_SHARE;
        if wide || wood {
            return None;
        }
    }
    let priority = priority(world, unit, person.player, person.resources);
    let hit = Hit { id: unit.id, priority, depth: lined.unwrap_or(boxed), lined: lined.is_some() };
    assert!(hit.lined || !wood, "wood needs its triangles");
    assert_eq!(hit.id, unit.id, "the unit tested");
    Some(hit)
}

/// Whether `candidate` takes the place of `best`, of the same pass, as the choice walks from
/// the last to the first: the first found; nearer by more than the tolerance; within it, of a
/// higher priority, or of the same and nearer. With a see-through mode on every depth counts
/// as within (`FUN_0050ec37` tests `+0x2ac` beside the tolerance), so the priority decides
/// through the trees.
fn replaces(candidate: Hit, best: Option<Hit>, (tolerance, see_through): (f32, bool)) -> bool {
    let Some(best) = best else { return true };
    let difference = candidate.depth - best.depth;
    let takes = if see_through || (-tolerance..=tolerance).contains(&difference) {
        candidate.priority > best.priority
            || (candidate.priority == best.priority && difference < 0.0)
    } else {
        difference < 0.0
    };
    assert!(tolerance >= 0.0, "a tolerance");
    assert!(!takes || difference < 0.0 || candidate.priority > best.priority, "a reason");
    takes
}

/// `FUN_0050e34b`: a unit's pick priority for `player`, with `resources` the caller's flag.
fn priority(world: &World<'_>, unit: &Unit, player: u8, resources: bool) -> u8 {
    let Some(class) = world.class(unit.class) else { return 0 };
    let resource = class.resource_type;
    let simple = !game::units::is_complex(class, unit.class);
    let base = if simple || unit.hit_points < 1 || unit.owner == 0 {
        match resource {
            3 => WOOD,
            4..=6 => 3,
            _ => 0,
        }
    } else if class.family == FAMILY_SIX {
        6
    } else if game::units::is_building(class) || world.is_wall_piece(unit.class) {
        1
    } else if unit.owner == player || !world.at_war(player, unit.owner) {
        4
    } else {
        6
    };
    let gathered = resources
        && !CITIZEN_CLASSES.contains(&class.unit_class)
        && (2..=6).contains(&resource)
        && unit.amount > 0;
    let priority = if gathered { 5 } else { base };
    assert!(priority <= 6, "seven priorities");
    assert!(!gathered || priority == 5, "the flag's resources");
    priority
}

/// Whether `unit`'s place projects within [`MARGIN_PIXELS`] of the frame.
fn near_frame(world: &World<'_>, projector: &Projector, unit: &Unit, size: (u32, u32)) -> bool {
    let z = crate::focus_points::footing(world, unit);
    let Some((px, py)) = projector.project([unit.x, unit.y, z]) else { return false };
    #[allow(clippy::cast_precision_loss, reason = "pixels")]
    let (w, h) = (size.0 as f32, size.1 as f32);
    let near = (-MARGIN_PIXELS..=w + MARGIN_PIXELS).contains(&px)
        && (-MARGIN_PIXELS..=h + MARGIN_PIXELS).contains(&py);
    assert!(px.is_finite() && py.is_finite(), "a projection");
    near
}

/// How opaque a building is drawn for its nearness to the perspective camera's front plane
/// (`ComputeObjectDrawOpacity_005044d7`, `view::model::near_opacity`): whole while its model's
/// sphere stands half a tile or more beyond the plane, fading to nothing as it reaches it;
/// anything else, and anything through the top-down view, whole.
fn near_fade(world: &World<'_>, (camera, projector): (&Camera, &Projector), unit: &Unit) -> f32 {
    let building = world.class(unit.class).is_some_and(game::units::is_building);
    if !building || !matches!(camera.lens, Lens::Perspective { .. }) {
        return 1.0;
    }
    let Some((centre, radius)) = world.model_sphere(unit.id) else { return 1.0 };
    let (width, height) = projector.size();
    let front = camera.front_clip(width, height);
    let fade = view::model::near_opacity(projector.depth(centre), radius.max(0.0), front);
    assert!((0.0..=1.0).contains(&fade), "an opacity");
    fade
}

/// The cursor's ray and the depth tolerance as shares of it. For the perspective camera the
/// ray runs from the near plane to the far one, where the original unprojects the pixel to the
/// viewport's two depths, and the tolerance is 3 over their difference (`_DAT_0082c494` over
/// far less near, `local_2c`); the near plane is the frame's front clip
/// (`ComputeFrontClip_0051ce31`, [`Camera::front_clip`]).
/// The top-down view, which the original plays only while it draws the whole map, keeps the
/// port's segment from above the target to below the floor and a tolerance of 3 world units.
fn ray_of(
    camera: &Camera,
    projector: &Projector,
    pixel: (f32, f32),
    size: (u32, u32),
) -> Option<([[f32; 3]; 2], f32)> {
    if camera.lens != Lens::Orthographic {
        let front = camera.front_clip(size.0, size.1);
        let ray = projector.ray_between_depths(pixel, (front, camera.rear()))?;
        let tolerance = TOLERANCE / (camera.rear() - front);
        assert!(tolerance > 0.0, "a tolerance");
        return Some((ray, tolerance));
    }
    let ray = projector.ray(pixel, (camera.target.2 + 40.0, -10.0))?;
    let length = distance(ray[0], ray[1]);
    if length <= 0.0 {
        return None;
    }
    assert!(length.is_finite(), "a segment");
    Some((ray, TOLERANCE / length))
}

/// The cursor's ray as a line from its near point to its far one, for the ground pick
/// (`view::terrain_pick`): the ray the units' pick uses, without its tolerance.
pub fn cursor_line(
    camera: &Camera,
    projector: &Projector,
    pixel: (f32, f32),
    size: (u32, u32),
) -> Option<view::terrain_pick::Line> {
    let ([near, far], _) = ray_of(camera, projector, pixel, size)?;
    Some(view::terrain_pick::Line::between(near, far))
}

/// The width on screen of `unit`'s model (`GERasterizer::GetPixelSize`, [`Projector::pixel_size`]
/// over the root model's sphere at its frame).
fn pixel_size(world: &World<'_>, projector: &Projector, unit: &Unit) -> f32 {
    let Some((centre, radius)) = world.model_sphere(unit.id) else { return 0.0 };
    let size = projector.pixel_size(centre, radius);
    assert!(radius >= 0.0 || size.is_nan() || size > 0.0, "a radius");
    size
}

/// The distance between two points.
fn distance(a: [f32; 3], b: [f32; 3]) -> f32 {
    let d = ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2) + (b[2] - a[2]).powi(2)).sqrt();
    assert!(d.is_finite(), "a distance");
    assert!(d >= 0.0, "not negative");
    d
}

#[cfg(test)]
mod tests {
    use super::{Hit, OPACITY_LEAST, replaces};

    /// An enemy's cloaked unit is listed only once its own fade reaches 0.6 + 0.35 / 0.6 × 0.4,
    /// about 0.83 (its drawn opacity reaching 0.35); its owner's and an ally's always; a body
    /// rotting under 0.35 of its time left is not.
    #[test]
    fn a_faint_model_is_not_listed() {
        let listed = |o: f32| o >= OPACITY_LEAST;
        assert!(!listed(view::model::cloaked_opacity(0.83, true)), "still too faint");
        assert!(listed(view::model::cloaked_opacity(0.84, true)), "faint, but listed");
        assert!(
            listed(view::model::cloaked_opacity(0.6, false)),
            "its owner's own, at its faintest"
        );
        assert!(!listed(view::model::rotting_opacity(340, 1000)) && listed(0.35));
    }

    fn hit(id: u32, priority: u8, depth: f32) -> Hit {
        Hit { id, priority, depth, lined: true }
    }

    /// The choice as `FUN_0050ec37` walks its hits: the first found is kept; a nearer one by
    /// more than the tolerance replaces it whatever its priority; within the tolerance a higher
    /// priority replaces it even farther away, the same priority only nearer, a lower one never.
    #[test]
    fn the_choice_weighs_depth_and_priority() {
        let tolerance = 0.1;
        let best = hit(1, 4, 0.5);
        assert!(replaces(hit(2, 0, 0.9), None, (tolerance, false)), "the first");
        assert!(replaces(hit(2, 0, 0.3), Some(best), (tolerance, false)), "nearer by more");
        assert!(!replaces(hit(2, 6, 0.7), Some(best), (tolerance, false)), "farther by more");
        assert!(replaces(hit(2, 6, 0.55), Some(best), (tolerance, false)), "higher, within");
        assert!(replaces(hit(2, 4, 0.45), Some(best), (tolerance, false)), "the same and nearer");
        assert!(!replaces(hit(2, 4, 0.55), Some(best), (tolerance, false)), "the same and farther");
        assert!(!replaces(hit(2, 1, 0.45), Some(best), (tolerance, false)), "lower, within");
        // See-through: any depth is within, so a farther unit of a higher priority wins.
        assert!(replaces(hit(2, 6, 0.7), Some(best), (tolerance, true)), "higher, far behind");
        assert!(!replaces(hit(2, 1, 0.3), Some(best), (tolerance, true)), "lower, far ahead");
    }
}
