//! The live view's effects that stand on units (`view::unit_effects`, `notes/rendering.md`
//! 10.6.2), and what makes them from the running world, which is only read:
//!
//! - **The plague** (`EECCPlague`, `notes/calamities.md` 4.6): its functor's infection
//!   (004afc69) makes the infected unit's class effect 22 (class `+0x3cc`: the vermin, "Plague
//!   (small)", "(med)", "(large)"; the Nano Virus on a machine) on each unit as it joins the
//!   contagion. Nothing keeps it: it ends with its lifetime or its unit **[sure]**.
//! - **The famine** (`EECCLeprosy`, 4.7): its functor's infection (004afa8f) makes class effect 21
//!   (`+0x3c8`: the flies, "Leprosy (small)" to "(large)") likewise **[sure]**.
//! - **The Shield Battery** (`EECCMorale::Update` 004abc90, 4.8): as its first graphic ends it
//!   makes its unit's class effect 23 (`+0x3d4`, "Calamity - Shield Battery (unit)") and keeps it
//!   (`+0x74`), and its `End` (004abba1) takes it away **[sure]**.
//! - **The hurricane and the anti-matter storm** (`SpawnStormUnit_004aad83`, 4.3): the calamity's
//!   second graphic is made on its storm unit as the storm is made **[sure]**.
//! - **The Ion Pulse Cannon** (`EEAEExtraDamageFunctor`'s infection, 004a73b3): class effect 24
//!   (`+0x3d0`, the pulse wave) on each unit it reaches **[sure]**.
//!
//! The view sees a unit join a contagion as a unit new in its calamity's list since the last
//! frame **[port]**. An effect is drawn only while its place is in the person's sight
//! (`EEEffect::PrepareDraw` returns 10 for a hidden effect) **[likely]**.

use std::collections::BTreeSet;
use view::effects::{Effects, Kind, Random};
use view::model_effects::Look;
use view::unit_effects::{Attached, Now, Sort, Stepped, UnitLook};

/// The effects kept at most: one on each unit a calamity holds.
const ATTACHED_MAX: usize = 2048;
const _: () = assert!(ATTACHED_MAX >= game::calamity::INFECTED_MAX);
/// The most units the calamities in play can have given one.
const MADE_MAX: usize = game::calamity::CALAMITIES_MAX * game::calamity::INFECTED_MAX;

/// What made an effect: its calamity's serial and the unit, and whether the calamity takes it
/// away as it ends (the Shield Battery's).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Held {
    pub effect: Attached,
    pub calamity: u32,
    pub kept: bool,
    pub shown: bool,
}

/// The effects on units, and the units each calamity has given one.
#[derive(Debug, Default)]
pub struct State {
    pub held: Vec<Held>,
    made: BTreeSet<(u32, u32)>,
    draws: u32,
}

/// The records' models and textures, by record.
pub type Shapes<'s> = &'s dyn Fn(u16) -> Option<view::model_effects::Shape<'s, 's>>;

/// The class effects a unit's class names for the calamities: the famine's, the plague's and
/// the Shield Battery's (effects 21, 22, 23), and the Ion Pulse Cannon's (24).
pub type Afflictions = (Option<u16>, Option<u16>, Option<u16>, Option<u16>);

impl State {
    /// One frame of `elapsed` milliseconds: makes the effects of the calamities' new units in
    /// `world` (by their classes' records in `library`, and the calamities' `records`), steps
    /// every effect, and makes the hurricanes' children into `effects`.
    pub fn feed(
        &mut self,
        effects: &mut Effects<'_>,
        (kinds, spawned): (&[Kind], &mut u32),
        (world, player, elapsed): (&game::world::World<'_>, u8, f32),
        (records, library): (&crate::calamity_view::Records, &crate::effects::Library),
    ) {
        let afflictions = |class: u16| library.afflictions(class);
        let shape = |record: u16| library.shape(record);
        let shapes: Shapes<'_> = &shape;
        self.make(kinds, world, (records, &afflictions), shapes);
        let living: BTreeSet<u32> = world.calamities().iter().map(|c| c.serial).collect();
        // A unit gone from the world is owed nothing more, so the record stays bounded.
        self.made.retain(|(serial, unit)| living.contains(serial) && world.unit(*unit).is_some());
        let mut kept = Vec::with_capacity(self.held.len());
        for mut held in self.held.drain(..) {
            if held.kept && !living.contains(&held.calamity) {
                continue;
            }
            let Some((kind, look)) = look_of(kinds, held.effect.kind) else { continue };
            let now = world.unit(held.effect.unit).map(|u| now_of(world, u, look.sort));
            match held.effect.step(&kind, &look, elapsed, now) {
                Stepped::Ends => continue,
                Stepped::Lives => {}
                Stepped::Spawns(child) => {
                    self.draws = self.draws.wrapping_add(1);
                    let mut random = Random::new(self.draws.wrapping_mul(0x2545_f491));
                    let at = spawn_point(world, &held.effect, (&kind, shapes), random.fraction());
                    crate::effects::burst(effects, (kinds, &mut *spawned), child, at, 1.0);
                    held.effect.rearm(&look, random.fraction());
                }
            }
            let [x, y, _] = held.effect.place;
            held.shown = crate::effects::in_sight(world.map(), player, (x, y));
            kept.push(held);
        }
        self.held = kept;
        assert!(self.held.len() <= ATTACHED_MAX, "a bounded list");
        assert!(self.made.len() <= MADE_MAX, "a bounded record");
    }

    /// A unit replaced by another (an upgrade, a trigger's) hands its effects over: the effect
    /// manager's slot 5 (004fc92e, from `ReplaceUnitEverywhere_00546f84`) runs every effect's
    /// slot 8 (`EEEffect::ReplaceUnit` 004f9a02), which moves one standing on the old unit to
    /// the new, where it goes on from the frame it had. The new unit is in its calamity's list
    /// by then (`EEContagionManager::SwapUnit`), so it is owed no second effect.
    pub fn replace_unit(&mut self, (old, new): (u32, u32)) {
        assert_ne!(old, new, "a replacement is another unit");
        for held in self.held.iter_mut().filter(|h| h.effect.unit == old) {
            held.effect.unit = new;
        }
        let moved: Vec<u32> =
            self.made.iter().filter(|(_, unit)| *unit == old).map(|(serial, _)| *serial).collect();
        for serial in moved {
            self.made.remove(&(serial, old));
            self.made.insert((serial, new));
        }
        assert!(self.held.iter().all(|h| h.effect.unit != old), "none left on the old unit");
    }

    /// Puts record `kind` on unit `unit`, as a scenario's trigger does (`CreateEffect_004fae07`),
    /// for its own life: no calamity takes it away.
    pub fn put(
        &mut self,
        library: &crate::effects::Library,
        world: &game::world::World<'_>,
        (unit, kind): (u32, u16),
    ) {
        let (Some((_, look)), Some(found)) = (look_of(&library.kinds, kind), world.unit(unit))
        else {
            return;
        };
        if self.held.len() >= ATTACHED_MAX {
            return;
        }
        let spinners = library
            .shape(kind)
            .map_or(view::orbitals::Spinners::NONE, |(m, _)| view::orbitals::Spinners::of(&m));
        let now = now_of(world, found, look.sort);
        let effect = Attached::new(kind, &look, (unit, now), spinners);
        self.held.push(Held { effect, calamity: u32::MAX, kept: false, shown: false });
        assert!(self.held.len() <= ATTACHED_MAX, "a bounded list");
        assert!(found.id == unit, "the unit asked for");
    }

    /// The effects to draw this frame.
    pub fn shown(&self) -> Vec<Attached> {
        let shown: Vec<Attached> = self.held.iter().filter(|h| h.shown).map(|h| h.effect).collect();
        assert!(shown.len() <= self.held.len(), "a subset");
        shown
    }

    /// Makes what each calamity's new units are owed.
    fn make(
        &mut self,
        kinds: &[Kind],
        world: &game::world::World<'_>,
        (records, afflictions): (&crate::calamity_view::Records, &dyn Fn(u16) -> Afflictions),
        shapes: Shapes<'_>,
    ) {
        use game::calamity::{
            KIND_EXTRA_DAMAGE, KIND_FAMINE, KIND_HURRICANE, KIND_MORALE, KIND_PLAGUE,
        };
        for calamity in world.calamities() {
            let Some(record) = records.get(calamity.class) else { continue };
            let serial = calamity.serial;
            let owed: Vec<(u32, Option<u16>, bool)> = match record.kind {
                KIND_PLAGUE | KIND_FAMINE => calamity
                    .afflicted()
                    .iter()
                    .filter_map(|id| world.unit(*id))
                    .map(|u| {
                        let (famine, plague, ..) = afflictions(u.class);
                        (u.id, if record.kind == KIND_PLAGUE { plague } else { famine }, false)
                    })
                    .collect(),
                KIND_EXTRA_DAMAGE if record.pulses => calamity
                    .afflicted()
                    .iter()
                    .filter_map(|id| world.unit(*id))
                    .map(|u| (u.id, afflictions(u.class).3, false))
                    .collect(),
                KIND_MORALE if calamity.cracked => calamity
                    .afflicted()
                    .first()
                    .and_then(|id| world.unit(*id))
                    .map(|u| (u.id, afflictions(u.class).2, true))
                    .into_iter()
                    .collect(),
                KIND_HURRICANE if calamity.storm != u32::MAX => {
                    vec![(calamity.storm, record.second, false)]
                }
                _ => Vec::new(),
            };
            for (unit, kind, kept) in owed {
                if self.held.len() >= ATTACHED_MAX || !self.made.insert((serial, unit)) {
                    continue;
                }
                let Some(kind) = kind else { continue };
                let (Some((_, look)), Some(found)) = (look_of(kinds, kind), world.unit(unit))
                else {
                    continue;
                };
                let spinners = shapes(kind).map_or(view::orbitals::Spinners::NONE, |(m, _)| {
                    view::orbitals::Spinners::of(&m)
                });
                let now = now_of(world, found, look.sort);
                let effect = Attached::new(kind, &look, (unit, now), spinners);
                self.held.push(Held { effect, calamity: serial, kept, shown: false });
            }
        }
        assert!(self.held.len() <= ATTACHED_MAX, "a bounded list");
        assert!(self.held.iter().all(|h| h.effect.place.iter().all(|v| v.is_finite())));
    }
}

/// Record `kind`'s model effect and its unit look, if it is one.
fn look_of(kinds: &[Kind], kind: u16) -> Option<(view::model_effects::ModelKind, UnitLook)> {
    let Some(Kind::Model(model)) = kinds.get(usize::from(kind)).copied() else { return None };
    let Look::OnUnit(look) = model.look else { return None };
    assert!(model.lifetime_milliseconds > 0 || model.radius.is_finite(), "a record");
    assert!(look.child.is_none_or(|c| c != kind), "not its own child");
    Some((model, look))
}

/// `unit` as an effect of `sort` sees it: the disease and the hurricane at its place (its
/// transformation's translation), the shield and the virus at its first `blast_wave` tag, else
/// its place (`PlaceEffectAtUnitTagPoint_004ef319`); its hit points, none once dead.
fn now_of(world: &game::world::World<'_>, unit: &game::units::Unit, sort: Sort) -> Now {
    let mut place = [unit.x, unit.y, unit.z];
    if matches!(sort, Sort::Shield | Sort::Virus) {
        let mut found = [[0.0f32; 3]; view::tags::POINTS_MAX];
        let count = crate::effects::tag_points(world, unit, view::tags::BLAST_WAVE, &mut found);
        if count > 0 {
            place = found[0];
        }
    }
    let hit_points =
        if unit.alive { i32::try_from(unit.hit_points).unwrap_or(i32::MAX) } else { 0 };
    assert!(place.iter().all(|v| v.is_finite()), "a place");
    assert!(hit_points >= 0, "hit points");
    Now { place, hit_points }
}

/// Where a hurricane makes its child (`EEE3DHurricane::GetSpawnPoint` 004e7ed2): its model's
/// `impact` tag `round(r · n)` (the last when that rounds up to `n` **[likely]**) at its frame,
/// scaled by its radius, through its storm's transformation; at the effect's place without tags
/// or a storm **[port: the original's point would stay at the origin]**.
fn spawn_point(
    world: &game::world::World<'_>,
    effect: &Attached,
    (kind, shapes): (&view::model_effects::ModelKind, Shapes<'_>),
    r: f32,
) -> [f32; 3] {
    let storm = world.unit(effect.unit).and_then(|u| world.body_of(u));
    let (Some(body), Some((model, _))) = (storm, shapes(effect.kind)) else { return effect.place };
    let mut found: [view::tags::Point<'_>; view::tags::POINTS_MAX] =
        [([0.0; 3], &[]); view::tags::POINTS_MAX];
    let count = view::tags::points(&model, effect.frame(), view::tags::IMPACT, &mut found);
    if count == 0 {
        return effect.place;
    }
    #[allow(clippy::cast_precision_loss, reason = "a few tags")]
    let pick = rts_engine::scalar::round_ties_even(r * count as f32);
    let which = usize::try_from(pick).unwrap_or(0).min(count - 1);
    let at = view::tags::place(&body.transform, kind.radius, found[which].0);
    assert!(which < count, "one of the tags");
    assert!(at.iter().all(|v| v.is_finite()), "a point");
    at
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An afflicted unit replaced by another hands its flies over: the same effect, on the new
    /// unit, whose calamity owes it no second; another unit's effect stays where it is.
    #[test]
    fn a_replaced_unit_hands_its_effects_over() {
        let look = UnitLook::read(Sort::Disease, [0.0; 6], None, [0, 0]);
        let now = Now { place: [10.0, 20.0, 1.0], hit_points: 100 };
        let on = |unit| {
            let effect = Attached::new(39, &look, (unit, now), view::orbitals::Spinners::NONE);
            Held { effect, calamity: 4, kept: false, shown: true }
        };
        let mut state = State { held: vec![on(7), on(8)], ..State::default() };
        state.made.extend([(4, 7), (4, 8), (5, 7)]);
        state.replace_unit((7, 30));
        assert_eq!(state.held, [on(30), on(8)]);
        assert_eq!(state.made.iter().copied().collect::<Vec<_>>(), [(4, 8), (4, 30), (5, 30)]);
    }

    /// Every record of the user's table that stands on a unit (the disease, the hurricane, the
    /// pulse wave, the virus and the shield) put on a unit of a real world: each steps for
    /// thirty seconds through the live feed, and what still stands draws. Skipped without the
    /// user's files.
    #[test]
    fn every_record_on_a_unit_steps_and_draws() {
        use crate::opengl::tests::{Gpu, both};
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
        let library = crate::effects::Library::load(&root);
        let calamities = crate::calamity_view::Records::load(&root);
        let on = *world.units().iter().find(|u| u.owner == 1 && u.alive && !u.held).unwrap();
        let records: Vec<u16> = (0u16..)
            .zip(&library.kinds)
            .filter(|(record, _)| look_of(&library.kinds, *record).is_some())
            .map(|(record, _)| record)
            .collect();
        assert!(records.len() >= 5, "a record of each sort");
        let mut particles = vec![view::effects::Particle::default(); 512];
        let mut emitters = vec![view::effects::Emitter::default(); 64];
        for record in records {
            let mut effects = Effects::new(&mut particles, &mut emitters);
            let (mut state, mut spawned, mut shown) = (State::default(), 0, 0);
            state.put(&library, &world, (on.id, record));
            assert_eq!(state.held.len(), 1, "record {record} stands");
            for _ in 0..600 {
                state.feed(
                    &mut effects,
                    (&library.kinds, &mut spawned),
                    (&world, 1, 50.0),
                    (&calamities, &library),
                );
                shown = shown.max(state.shown().len());
            }
            assert_eq!(shown, 1, "record {record} is seen over the person's own unit");
            state = State::default();
            state.put(&library, &world, (on.id, record));
            let at = (&*world, 1, 50.0);
            state.feed(&mut effects, (&library.kinds, &mut spawned), at, (&calamities, &library));
            let standing = state.shown();
            let camera = view::scene::Camera::perspective((on.x, on.y), on.z, 1.0);
            let (image, _) = both(Gpu::OpenGl, (320, 240), &|list| {
                list.clear(0, 1.0);
                let mut indices = vec![0u16; view::model::MODEL_INDICES_MAX];
                let sun = view::model::Sun::UNITS;
                let shape = |r: u16| library.shape(r);
                let picture = |r: u16| library.picture(r);
                let kinds = library.kinds.as_slice();
                let lit = (&camera, &sun);
                view::unit_effects::draw(&standing, kinds, &shape, lit, list, &mut indices);
                view::unit_effects::draw_pulses(&standing, (kinds, &picture), &camera, list);
            });
            let lit = image.iter().filter(|p| **p & 0x00ff_ffff != 0).count();
            assert!(lit > 0, "record {record} draws");
        }
    }
}
