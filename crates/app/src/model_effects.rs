//! The live view's model effects (`view::model_effects`, `notes/rendering.md` 10.9): their
//! graphics' models and textures, and what makes them from the running world: a crashing
//! helicopter's splash, a healer's beam, a teleport's going and coming. The world is only read.

use std::collections::BTreeMap;
use view::effects::{Effects, Kind, Spawn};
use view::model_effects::{Beam, BeamStart, Look, Shape};

/// The splashes a crashing helicopter makes at most in one frame (one a tick).
const SPLASHES_PER_FRAME_MAX: u32 = 4;
/// The simulation's tick, in milliseconds: a sinking helicopter splashes once a tick.
const TICK_MILLISECONDS: f32 = 50.0;
const _: () = assert!(SPLASHES_PER_FRAME_MAX >= 1 && TICK_MILLISECONDS > 0.0);

/// A texture's picture: width, height, `0xAARRGGBB` texels.
type Picture = (u32, u32, Vec<u32>);

/// Each model effect record's model file and texture, by record position (none for others).
#[derive(Debug, Default)]
pub struct Shapes {
    shapes: Vec<Option<(Vec<u8>, Option<Picture>)>>,
    /// Each nuclear explosion's record and files.
    smokes: Vec<(u16, SmokeFiles)>,
}

/// A nuclear explosion's files (`EEE3DNuclearExplosion::Draw` 004ea9e7): its graphic's animation
/// 11's and 9's models, animation 9's texture on both, and animation 0's for its flash.
#[derive(Debug, Default)]
struct SmokeFiles {
    stem: Vec<u8>,
    cap: Vec<u8>,
    smoke: Option<Picture>,
    flash: Option<Picture>,
}

impl SmokeFiles {
    /// The stem's and the cap's animations of the graphic, and the flash's.
    const STEM: usize = 11;
    const CAP: usize = 9;
    const FLASH: usize = 0;

    fn load(
        root: &std::path::Path,
        names: &crate::scene::GraphicNames,
        drops: &crate::scene::Drops,
    ) -> Option<SmokeFiles> {
        let model = |name: &str| world_builder::model_files::read(root, name);
        let picture = |name: &str| {
            let path = root.join(format!("game/data/textures/{name}.sst"));
            crate::scene::picture_below(&path, drops.of(name))
        };
        let files = SmokeFiles {
            stem: model(names.of(Self::STEM).0)?,
            cap: model(names.of(Self::CAP).0)?,
            smoke: picture(names.of(Self::CAP).1),
            flash: picture(names.of(Self::FLASH).1),
        };
        assert!(!files.stem.is_empty() && !files.cap.is_empty(), "two models");
        Some(files)
    }
}

/// A picture as the rasterizer reads it.
fn texture_of((width, height, texels): &Picture) -> render::raster::Texture<'_> {
    assert_eq!(texels.len(), (*width * *height) as usize, "a whole picture");
    assert!(*width > 0 && *height > 0, "a picture with texels");
    render::raster::Texture { width: *width, height: *height, texels, levels: &[] }
}

/// Each `dbgraphics` graphic's base model name and texture name, by position.
pub(crate) fn graphic_names(db: &std::path::Path) -> Vec<(String, String)> {
    let bytes = std::fs::read(db.join("dbgraphics.dat")).unwrap_or_default();
    let mut names: Vec<(String, String)> = Vec::new();
    let framed = db::variable::frame("dbgraphics.dat", &bytes, &mut |piece| {
        if piece.kind == "graphic_model" {
            names.push((world_builder::files::base(piece.record.bytes), String::new()));
        } else if let (Some(last), "graphic_texture") = (names.last_mut(), piece.kind) {
            last.1 = world_builder::files::base(piece.record.bytes);
        }
    });
    if framed.is_err() {
        return Vec::new();
    }
    assert!(names.iter().all(|(m, t)| !m.contains(['\\', '/']) && !t.contains('\\')), "bases");
    names
}

impl Shapes {
    /// Loads the model and texture of every model effect in `kinds` from the user's files under
    /// `root`, and gives each its model's height (the top of its first frame's bounds, which a
    /// teleport stands below or above its unit by **[likely**: the original reads it through the
    /// graphic's `+0x234`**]**). A missing file leaves that record undrawn.
    pub fn load(root: &std::path::Path, kinds: &mut [Kind], drops: &crate::scene::Drops) -> Shapes {
        let db = root.join("game/data/db");
        let names = graphic_names(&db);
        let mut shapes = Vec::with_capacity(kinds.len());
        for kind in kinds.iter_mut() {
            let Kind::Model(model_kind) = kind else {
                shapes.push(None);
                continue;
            };
            let named = usize::try_from(model_kind.graphic).ok().and_then(|g| names.get(g));
            // An additive pass draws its unit's model, and a pulse wave a level quad: only their
            // graphics' textures are their own.
            let pulse = matches!(model_kind.look, Look::OnUnit(l)
                if l.sort == view::unit_effects::Sort::Pulse);
            if pulse || model_kind.look == Look::Additive {
                let texture = named.map(|(_, t)| t).filter(|t| !t.is_empty());
                let sst = |t: &String| root.join(format!("game/data/textures/{t}.sst"));
                shapes.push(Some((
                    Vec::new(),
                    texture.and_then(|t| crate::scene::picture_below(&sst(t), drops.of(t))),
                )));
                continue;
            }
            let Some((model_name, texture_name)) = named.filter(|(m, _)| !m.is_empty()) else {
                shapes.push(None);
                continue;
            };
            let Some(bytes) = world_builder::model_files::read(root, model_name) else {
                shapes.push(None);
                continue;
            };
            let Ok((model, _)) = model::Model::parse(&bytes) else {
                shapes.push(None);
                continue;
            };
            if let Some([_, top]) = model.bounds(0) {
                model_kind.height = top[2].max(0.0);
            }
            let sst = root.join(format!("game/data/textures/{texture_name}.sst"));
            let picture = if texture_name.is_empty() {
                None
            } else {
                crate::scene::picture_below(&sst, drops.of(texture_name))
            };
            shapes.push(Some((bytes, picture)));
        }
        assert_eq!(shapes.len(), kinds.len(), "a slot per record");
        assert!(
            shapes
                .iter()
                .zip(kinds.iter())
                .all(|(s, k)| s.is_none() || matches!(k, Kind::Model(_))),
            "only model effects have models"
        );
        let nuclear = |kind: &Kind| match kind {
            Kind::Model(m) if matches!(m.look, Look::Nuclear(_)) => Some(m.graphic),
            _ => None,
        };
        let mut smokes = Vec::new();
        if kinds.iter().any(|k| nuclear(k).is_some()) {
            let names = crate::scene::graphic_names(&db).unwrap_or_default();
            for (record, kind) in (0u16..).zip(kinds.iter()) {
                let graphic = nuclear(kind).and_then(|g| usize::try_from(g).ok());
                let named = graphic.and_then(|g| names.get(g));
                let files = named.and_then(|n| SmokeFiles::load(root, n, drops));
                smokes.extend(files.map(|files| (record, files)));
            }
        }
        Shapes { shapes, smokes }
    }

    /// What record `record`'s nuclear explosion draws with, if its files loaded.
    pub fn smoke(&self, record: u16) -> Option<view::blasts::Smoke<'_, '_>> {
        let (_, files) = self.smokes.iter().find(|(r, _)| *r == record)?;
        let (stem, _) = model::Model::parse(&files.stem).ok()?;
        let (cap, _) = model::Model::parse(&files.cap).ok()?;
        let smoke = files.smoke.as_ref().map(texture_of);
        let flash = files.flash.as_ref().map(texture_of);
        assert!(self.smokes.len() <= self.shapes.len(), "a record each");
        assert!(stem.frames > 0 && cap.frames > 0, "two models with a frame");
        Some(view::blasts::Smoke { stem, cap, smoke, flash })
    }

    /// Record `record`'s texture alone, if it loaded: an additive pass's.
    pub fn picture(&self, record: u16) -> Option<render::raster::Texture<'_>> {
        let (_, picture) = self.shapes.get(usize::from(record))?.as_ref()?;
        let (width, height, texels) = picture.as_ref()?;
        assert_eq!(texels.len(), (*width * *height) as usize, "a whole picture");
        assert!(*width > 0 && *height > 0, "a picture with texels");
        Some(render::raster::Texture { width: *width, height: *height, texels, levels: &[] })
    }

    /// Record `record`'s model and texture, if they loaded.
    pub fn shape(&self, record: u16) -> Option<Shape<'_, '_>> {
        let (bytes, picture) = self.shapes.get(usize::from(record))?.as_ref()?;
        let (model, _) = model::Model::parse(bytes).ok()?;
        let texture = picture.as_ref().map(|(width, height, texels)| {
            assert_eq!(texels.len(), (*width * *height) as usize, "a whole picture");
            render::raster::Texture { width: *width, height: *height, texels, levels: &[] }
        });
        assert!(model.lods() >= 1 || model.frames == 0, "a parsed model");
        Some((model, texture))
    }
}

/// What the model effects keep between frames: the beams kept, by healer, each frame's splash
/// carry, by crashing unit, and the teleports seen, with whether each has come back.
#[derive(Debug, Default)]
pub struct State {
    pub beams: BTreeMap<u32, Beam>,
    pub splashes: BTreeMap<u32, f32>,
    teleports: Vec<(crate::calamity_view::Key, bool)>,
    watching: bool,
    /// This frame's beams, for the draw.
    pub drawn: Vec<Beam>,
    /// The beams made once between two units, running out their lifetimes ([`shots`]).
    shots: Vec<Shot>,
    /// The Shield Batteries and plagues seen, and whether the first frame has looked.
    batteries: Vec<crate::calamity_view::Key>,
    armed: bool,
    /// The beams asked for this frame by the effects' feed.
    pub pending: Vec<Ask>,
    /// The beams asked for this frame that a calamity keeps as its graphic (the instance's
    /// `+0x74`), by its key, and the calamities that ended this frame, whose kept beams go
    /// (`EECCAreaEffect::End` 004a9a35 removes its graphic through `FUN_004fbeb2`).
    pub owned: Vec<(Ask, crate::calamity_view::Key)>,
    pub ended: Vec<crate::calamity_view::Key>,
}

impl State {
    /// Hands the beams from or to unit `old` to `new`, both ends (`EEE3DTracerBeam`'s slot 8,
    /// 004f344c, over `EEEffect::ReplaceUnit` 004f9a02).
    pub fn replace_unit(&mut self, (old, new): (u32, u32)) {
        assert_ne!(old, new, "a replacement is another unit");
        for shot in &mut self.shots {
            if shot.from == old {
                shot.from = new;
            }
            if shot.to == End::Unit(old) {
                shot.to = End::Unit(new);
            }
        }
        assert!(self.shots.iter().all(|s| s.from != old && s.to != End::Unit(old)), "both ends");
    }
}

/// Where a beam made once ends: at a unit, which it follows, or at a point.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum End {
    Unit(u32),
    Point([f32; 3]),
}

/// A beam asked for: its record, the unit it runs from, and its end.
pub type Ask = (u16, u32, End);

/// A beam made between two units (`CreateEffectBetweenUnits_004fb4df`) or from a unit to a
/// point (`FUN_004fb6d4`), which follows its units while they stand and runs out its record's
/// lifetime.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Shot {
    beam: Beam,
    from: u32,
    to: End,
    /// The calamity that keeps it as its graphic, if one does.
    owner: Option<crate::calamity_view::Key>,
}

/// The beams made once at most at a time **[port]**.
const SHOTS_MAX: usize = 64;

/// The splashes of sinking helicopters (`EEPMHelicopter::UpdateCrash` 0054cc8c): every tick
/// that a crashing body is at or below sea level over a tile whose height (its lowest corner,
/// `RTSTile+0x10`) is below 0, its class's effect 5 (`class+0x394`, the Water Splash on every
/// aircraft) is made at its place at height 0. The view counts the ticks by the frame's game
/// milliseconds **[port]**. An airplane's crash (0054b540) makes one only on the tick its dive
/// reaches sea level, which the view does not draw **[port]**.
pub fn splashes(
    effects: &mut Effects<'_>,
    (kinds, spawned): (&[Kind], &mut u32),
    (world, player, elapsed): (&game::world::World<'_>, u8, f32),
    (splash_of, carry): (&dyn Fn(u16) -> Option<u16>, &mut BTreeMap<u32, f32>),
) {
    let map = world.map();
    let before = carry.len();
    let mut kept = BTreeMap::new();
    let helicopter = |u: &game::units::Unit| {
        let kind = world.kind(u.owner, u.class).unit_class;
        game::physics::model(kind) == game::physics::Model::Helicopter
    };
    for unit in world.units().iter().filter(|u| u.crashing() && u.z <= 0.0 && helicopter(u)) {
        let Some(record) = splash_of(unit.class) else { continue };
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "on the map")]
        let tile = (unit.x.max(0.0) as u32, unit.y.max(0.0) as u32);
        if tile.0 >= map.side() || tile.1 >= map.side() || map.lowest(tile.0, tile.1) >= 0.0 {
            continue;
        }
        let mut due = carry.get(&unit.id).copied().unwrap_or(TICK_MILLISECONDS) + elapsed;
        let mut made = 0;
        while due >= TICK_MILLISECONDS && made < SPLASHES_PER_FRAME_MAX {
            due -= TICK_MILLISECONDS;
            made += 1;
            if crate::effects::in_sight(map, player, (unit.x, unit.y)) {
                *spawned = spawned.wrapping_add(1);
                let seed = spawned.wrapping_mul(0x9e37_79b9);
                let at = [unit.x, unit.y, 0.0];
                effects
                    .spawn(kinds, Spawn { kind: record, at, velocity: [0.0; 3], scale: 1.0, seed });
            }
        }
        kept.insert(unit.id, due.min(TICK_MILLISECONDS));
    }
    *carry = kept;
    assert!(carry.len() <= world.units().len(), "a carry per crashing unit");
    assert!(carry.values().all(|c| (0.0..=TICK_MILLISECONDS).contains(c)), "a part of a tick");
    assert!(before <= world.units().len(), "the last frame's were units");
}

/// The healers' effects (`EEUnitClass::HealUnit_00621019`): while a unit heals (its goal a heal,
/// its animation the healing one, which HealUnit plays only within range) its class's effect 6
/// (`class+0x380`) plays: a beam (type 64, the Mech Priest Healing Beam) from it to its healee
/// (`CreateEffectBetweenUnits_004fb4df`), or an emitter (the priests' sparkles) on it. The
/// original makes it again on each heal; the view keeps one while the healing lasts **[port]**.
/// A beam runs from the healer's weapon mount in use (the record's `+0x90` of 0,
/// `FUN_004f295f`) to the healee's aim point.
pub fn heals(
    effects: &mut Effects<'_>,
    kinds: &[Kind],
    (world, player, elapsed): (&game::world::World<'_>, u8, f32),
    heal_of: &dyn Fn(u16) -> Option<u16>,
    state: &mut State,
) {
    let mut kept: BTreeMap<u32, Beam> = BTreeMap::new();
    for unit in world.living().filter(|u| !u.held) {
        let game::behavior::Target::Heal { id, .. } = unit.goal.target else { continue };
        if unit.animation != game::animation::HEAL {
            continue;
        }
        let (Some(record), Some(healee)) = (heal_of(unit.class), world.unit(id)) else {
            continue;
        };
        if !crate::effects::in_sight(world.map(), player, (unit.x, unit.y)) {
            continue;
        }
        match kinds.get(usize::from(record)) {
            Some(Kind::Model(kind)) => {
                let Look::Beam(look) = kind.look else { continue };
                let mut beam =
                    state.beams.get(&unit.id).copied().unwrap_or_else(|| Beam::new(record, &look));
                beam.from = beam_start(world, unit, look.start);
                beam.to = crate::effects::aim_point(world, healee);
                if beam.kind == record && beam.step(kind, &look, elapsed) {
                    kept.insert(unit.id, beam);
                }
            }
            Some(Kind::Emitter(_)) => {
                effects.keep(
                    kinds,
                    (record, u64::from(unit.id) << 16 | 1 << 42),
                    mount_point(world, unit),
                );
            }
            _ => {}
        }
    }
    state.beams = kept;
    state.drawn.clear();
    state.drawn.extend(state.beams.values().copied());
    assert_eq!(state.drawn.len(), state.beams.len(), "every kept beam drawn");
    assert!(state.beams.len() <= world.units().len(), "a beam a healer");
}

/// The calamities' beams between units, where `player` sees either end:
///
/// - the Shield Battery's first graphic (`EECCMorale::Begin` 004abaf2: class `+0x28`, record
///   0x94, the "Shield Battery (shot)" beam, 152) from its caster (`+0x48`) to its unit, as it is
///   cast; and likewise the Mech Virus's (`EECCPlague::CreateSpreadEffect_004ac025`, from its
///   `Begin`: the class's graphic of type 64, record 191 "Calamity - Nano Virus (attack
///   effect)", made between the caster and the target, `CreateEffectBetweenUnits_004fb4df`; the
///   Plague's graphic, type 35, goes to `CreateGroundMarkingEffect_004fbc68` instead, whose
///   factory makes nothing of that type), the record's `+0x90` 1 starting it at the caster's impact tag;
/// - what the effects' feed asked for this frame (`State::pending`): the anti-matter storm's
///   third graphic (`EECCHurricane::Update` 004ab020, record 0x9c, the "Anti Matter Storm
///   (attack)" beam, 193) from the storm to each unit a pulse blows on, which a graphic of type 8
///   would rather strike as lightning (`effects.rs` `hurricane_lightning`); and a start's or an
///   infection's graphic that is a beam (`effects.rs` `calamity_graphic`), made at a point with
///   the caster (`FUN_004fb6d4`, `EEE3DTracerBeam` 004f2878): the Resonator's first (202,
///   "Inferno (beam)", `EECCAreaEffect::Begin` 004a98ed) to its point and its second (154) to
///   the foot of each unit it afflicts (`EEAreaEffectFunctor::Infect` 004a7486), and the
///   anti-matter storm's first (193) to its point.
///
/// Each runs from its source's weapon mount, or where its record says ([`BeamStart`]), to its target's aim point, following both while
/// they stand, until its lifetime runs out (`EEE3DTracerBeam::Update` 004f347d).
pub fn shots(
    kinds: &[Kind],
    (world, player, elapsed): (&game::world::World<'_>, u8, f32),
    records: &crate::calamity_view::Records,
    state: &mut State,
) {
    let mut seen = Vec::new();
    for calamity in world.calamities() {
        let Some(record) = records.get(calamity.class) else { continue };
        let between = [game::calamity::KIND_MORALE, game::calamity::KIND_PLAGUE];
        if !between.contains(&record.kind) {
            continue;
        }
        let key = crate::calamity_view::key(calamity);
        seen.push(key);
        let target = calamity.infected[..usize::from(calamity.infected_count).min(1)].first();
        if let (true, false, Some(first), Some(target)) =
            (state.armed, state.batteries.contains(&key), record.first, target)
        {
            state.pending.push((first, calamity.caster, End::Unit(*target)));
        }
    }
    state.batteries = seen;
    state.armed = true;
    let map = world.map();
    let asked = state.pending.drain(..).map(|ask| (ask, None));
    let owned = state.owned.drain(..).map(|(ask, key)| (ask, Some(key)));
    for ((record, from, to), owner) in asked.chain(owned) {
        let Some(Kind::Model(kind)) = kinds.get(usize::from(record)) else { continue };
        let end = match to {
            End::Unit(id) => world.unit(id).map(|u| crate::effects::aim_point(world, u)),
            End::Point(point) => Some(point),
        };
        let (Look::Beam(look), Some(source), Some(end)) = (kind.look, world.unit(from), end) else {
            continue;
        };
        let seen = |x: f32, y: f32| crate::effects::in_sight(map, player, (x, y));
        if state.shots.len() < SHOTS_MAX && (seen(source.x, source.y) || seen(end[0], end[1])) {
            let beam = Beam {
                from: beam_start(world, source, look.start),
                to: end,
                ..Beam::new(record, &look)
            };
            state.shots.push(Shot { beam, from, to, owner });
        }
    }
    let ended = core::mem::take(&mut state.ended);
    state.shots.retain(|shot| shot.owner.is_none_or(|key| !ended.contains(&key)));
    state.shots.retain_mut(|shot| {
        let Some(Kind::Model(kind)) = kinds.get(usize::from(shot.beam.kind)) else { return false };
        let Look::Beam(look) = kind.look else { return false };
        if let Some(source) = world.unit(shot.from).filter(|u| u.alive) {
            shot.beam.from = beam_start(world, source, look.start);
        }
        if let End::Unit(id) = shot.to
            && let Some(target) = world.unit(id).filter(|u| u.alive)
        {
            shot.beam.to = crate::effects::aim_point(world, target);
        }
        shot.beam.step(kind, &look, elapsed)
    });
    state.drawn.extend(state.shots.iter().map(|shot| shot.beam));
    assert!(state.pending.is_empty(), "every beam asked for taken");
    assert!(state.owned.is_empty() && state.ended.is_empty(), "every ask and end taken");
    assert!(state.shots.len() <= SHOTS_MAX, "a bounded list");
}

/// The weapon mount `unit`'s next shot leaves from (`+0x2e8`, turned with its turret;
/// `World::muzzle`), as the beams and the linear projectiles find their start (`FUN_004f295f`,
/// 004dc446), or its aim point when its animation has no mounts.
pub(crate) fn mount_point(world: &game::world::World<'_>, unit: &game::units::Unit) -> [f32; 3] {
    let mut points = [[0.0f32; 3]; view::tags::POINTS_MAX];
    let count = crate::effects::tag_points(world, unit, view::tags::WEAPON_MOUNT, &mut points);
    let muzzle = if count > 0 { world.muzzle(unit) } else { None };
    let at = muzzle.unwrap_or_else(|| crate::effects::aim_point(world, unit));
    assert!(at.iter().all(|v| v.is_finite()), "a point");
    assert!(count <= view::tags::POINTS_MAX, "a bounded list");
    at
}

/// Where a beam leaves `unit` (`FUN_004f295f`, which the constructors and every update call),
/// as its record says ([`BeamStart`]). A unit without an impact tag sends it from the map's
/// origin in the original, whose point stays as it was cleared; here from its aim point
/// **[port]**.
fn beam_start(
    world: &game::world::World<'_>,
    unit: &game::units::Unit,
    start: BeamStart,
) -> [f32; 3] {
    let at = match start {
        BeamStart::Mount => mount_point(world, unit),
        BeamStart::Impact => {
            let mut points = [[0.0f32; 3]; 1];
            match crate::effects::tag_points(world, unit, view::tags::IMPACT, &mut points) {
                0 => crate::effects::aim_point(world, unit),
                _ => points[0],
            }
        }
        BeamStart::Aim => crate::effects::aim_point(world, unit),
    };
    assert!(at.iter().all(|v| v.is_finite()), "a point");
    at
}

/// The teleports' graphics (`EECCTeleport::Begin` 004ac171 makes the calamity's first graphic,
/// the "out", on its caster; `PlaceCasterNearPoint_004ac2d8` makes the second, the "in", on it
/// where it comes down), where `player` sees the caster.
pub fn teleports(
    effects: &mut Effects<'_>,
    (kinds, spawned): (&[Kind], &mut u32),
    (world, player): (&game::world::World<'_>, u8),
    records: &crate::calamity_view::Records,
    state: &mut State,
) {
    let mut seen = Vec::new();
    for calamity in world.calamities() {
        let Some(record) = records.get(calamity.class) else { continue };
        if record.kind != game::calamity::KIND_TELEPORT {
            continue;
        }
        let key = crate::calamity_view::key(calamity);
        let before = state.teleports.iter().find(|(k, _)| *k == key).map(|(_, r)| *r);
        seen.push((key, calamity.returned));
        let graphic = match before {
            None if state.watching => record.first,
            Some(false) if calamity.returned => record.second,
            _ => None,
        };
        let caster = world.unit(calamity.caster).filter(|u| u.alive && !u.held);
        let (Some(graphic), Some(caster)) = (graphic, caster) else { continue };
        if usize::from(graphic) >= kinds.len()
            || !crate::effects::in_sight(world.map(), player, (caster.x, caster.y))
        {
            continue;
        }
        let ground = crate::calamity_view::graphic_height(world.map(), (caster.x, caster.y));
        let at = [caster.x, caster.y, ground.unwrap_or(0.0).max(caster.z)];
        *spawned = spawned.wrapping_add(1);
        let seed = spawned.wrapping_mul(0x9e37_79b9);
        effects.spawn(kinds, Spawn { kind: graphic, at, velocity: [0.0; 3], scale: 1.0, seed });
    }
    state.teleports = seen;
    state.watching = true;
    assert!(state.teleports.len() <= world.calamities().len(), "a teleport a calamity");
    assert!(state.watching, "watching from the first frame");
}

#[cfg(test)]
mod tests {
    use view::effects::{Effects, Emitter, Kind, Particle, Spawn};
    use view::model_effects::{Beam, Look};

    /// A splash (record 2) 900 ms on, a teleport "out" (149), a tracer (19) along its line, two
    /// debris pieces (222, 119), the healing beam (150) and a Fireball's additive pass (50) over
    /// a model, from the user's files, drawn from above through software and each GPU that
    /// starts: software draws them, and the GPUs agree but for a few pixels. Skips without `game/`.
    #[test]
    fn the_model_effects_draw_alike_in_software_and_on_the_gpu() {
        use crate::opengl::tests::{Gpu, both, difference};
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        if !root.join("game/data/db/dbgfxeffects.dat").exists() {
            return;
        }
        let library = crate::effects::Library::load(&root);
        let kinds = library.kinds.as_slice();
        let (mut particles, mut emitters) =
            (vec![Particle::default(); 64], vec![Emitter::default(); 8]);
        let mut effects = Effects::new(&mut particles, &mut emitters);
        let at =
            |kind: u16, at: [f32; 3]| Spawn { kind, at, velocity: [0.0; 3], scale: 1.0, seed: 7 };
        assert!(effects.spawn(kinds, at(2, [8.0, 8.0, 0.0])) >= 1, "a splash");
        assert!(effects.spawn(kinds, at(149, [10.0, 8.0, 0.0])) >= 1, "a teleport");
        effects.update(kinds, 900.0, &|_, _| Some((0.0, [0.0, 0.0, 1.0])));
        // A tracer (record 19) a third of its way along a shot's line.
        let line = [3.0, 2.0, 0.2];
        let tracer = Spawn { velocity: line, ..at(19, [6.5, 7.5, 0.6]) };
        assert_eq!(effects.spawn(kinds, tracer), 1, "a tracer");
        // Debris pieces (records 222, the artillery's, and 119, the burning debris's) thrown up.
        for (record, x) in [(222u16, 9.0f32), (119, 7.5)] {
            let piece = Spawn { velocity: [0.5, 0.2, 1.0], ..at(record, [x, 9.5, 0.5]) };
            assert_eq!(effects.spawn(kinds, piece), 1, "a debris piece");
        }
        effects.update(kinds, 50.0, &|_, _| Some((0.0, [0.0, 0.0, 1.0])));
        let Some(Kind::Model(kind)) = kinds.get(150).copied() else { panic!("the beam") };
        let Look::Beam(look) = kind.look else { panic!("a beam") };
        let beam = Beam { from: [6.0, 9.0, 0.5], to: [9.0, 11.0, 0.5], ..Beam::new(150, &look) };
        let camera = view::scene::Camera::top_down((8.0, 9.0, 0.0), 4.0);
        let sun = view::model::Sun::UNITS;
        let in_flight = effects.particles();
        let shape = |record: u16| library.shape(record);
        // The Fireball (record 50, an additive pass) over the splash's model, standing in for a
        // flaming shot's, with its own texture.
        assert!(matches!(kinds.get(50), Some(Kind::Model(m)) if m.look == Look::Additive));
        assert!(library.picture(50).is_some(), "the Fireball's texture loads");
        let (unit_model, _) = library.shape(2).expect("the splash's model");
        let unit_models = [unit_model];
        let mut placed = render::math::Matrix::translation(9.0, 10.0, 0.5);
        (placed.0[0], placed.0[5], placed.0[10]) = (0.6, 0.6, 0.6);
        let passes = [view::model_effects::Pass { kind: 50, model: 0, world: placed, frame: 0 }];
        let picture = |record: u16| library.picture(record);
        let gpus = [Gpu::OpenGl, Gpu::Metal];
        for gpu in gpus.into_iter().take(if cfg!(target_os = "macos") { 2 } else { 1 }) {
            let (software, drawn) = both(gpu, (160, 120), &|list| {
                list.clear(0, 1.0);
                let mut indices = vec![0u16; view::model::MODEL_INDICES_MAX];
                let beams = [beam];
                let written = view::model_effects::draw(
                    (in_flight, &beams, None),
                    kinds,
                    &shape,
                    &camera,
                    &sun,
                    list,
                    &mut indices,
                );
                assert!(written > 0, "triangles drawn");
                let lit = (&camera, &sun);
                let passed = view::model_effects::draw_passes(
                    &passes,
                    (&unit_models, &picture),
                    lit,
                    list,
                    &mut indices,
                );
                assert!(passed > 0, "the pass draws the unit's model again");
            });
            assert!(software.iter().any(|p| p & 0x00ff_ffff != 0), "something shows");
            let Some(drawn) = drawn else { continue };
            let (largest, mean, share) = difference(&software, &drawn, 16);
            eprintln!("{gpu:?} model effects: max {largest}, mean {mean:.3}, {share:.4} past 16");
            assert!(mean < 1.0 && share < 0.02, "the GPU draws them as software does");
        }
    }

    /// The user's Water Splash (record 2), teleports (149, 180) and the healing beam (150) load
    /// their graphics' models, the teleports with a model's height. Skips without `game/`.
    #[test]
    fn the_model_effects_load_their_models() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        if !root.join("game/data/db/dbgfxeffects.dat").exists() {
            return;
        }
        let library = crate::effects::Library::load(&root);
        for record in [2u16, 149, 180, 150] {
            let Some(Kind::Model(kind)) = library.kinds.get(usize::from(record)) else {
                panic!("record {record} is a model effect");
            };
            assert!(library.shape(record).is_some(), "record {record}'s model loads");
            assert!(kind.height > 0.0, "a model with a height");
        }
        let Some(Kind::Model(tracers)) = library.kinds.get(19) else { panic!("a model effect") };
        assert!(matches!(tracers.look, Look::Tracer { .. }), "the tracers fly as a model");
        assert!(library.shape(19).is_some(), "the tracers' model loads");
    }
}
