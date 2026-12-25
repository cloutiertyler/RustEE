//! The graphic effects a scenario's triggers show (`game::shown_graphics`, `notes/weather.md`
//! 6): rain and snow over an area (`view::weather`), an effect at a tile or on a unit, and what
//! stays on a unit: a damage effect or smoke, and a pulse wave, a hurricane or a shield
//! (`crate::unit_effects`). It also runs the units' breath. The world is only read.
//!
//! **[port]** An effect made while the person does not see its place is not made at all, as the
//! app's other bursts; storms run everywhere and show only while the person sees the tile of
//! their middle, as the original's do, and are heard everywhere (`crate::storm_sounds`).

use std::collections::BTreeMap;
use view::effects::{Effects, Kind, Spawn};
use view::weather::{Drop, Storm, TICK_MILLISECONDS};

/// The storms and the effects kept on units at most; a campaign has a handful.
const STORMS_MAX: usize = 32;
const KEPT_MAX: usize = 256;
/// The ticks one frame runs at most: the longest step the effects take.
const TICKS_PER_FRAME_MAX: u32 = 20;

/// What the triggers have shown and still runs.
#[derive(Debug, Default)]
pub struct State {
    storms: Vec<(Storm, Vec<Drop>, bool)>,
    /// Each storm's number, in step with `storms`, and how many there have been.
    numbers: Vec<u32>,
    stormed: u32,
    /// Damage effects and smokes put on units, by unit and record.
    burning: Vec<(u32, u16)>,
    /// How many effects the world had shown at the last frame.
    seen: u32,
    /// The milliseconds not yet a whole physics tick.
    carry: f32,
    /// Each breathing unit's idle animation and frame last frame (`crate::breath`).
    breaths: BTreeMap<u32, (u8, u16)>,
    /// The drops' texture and the flakes'.
    pictures: [Option<(u32, u32, Vec<u32>)>; 2],
}

impl State {
    /// Loads the drops' textures (`textures\raindrop`, `textures\snowflake`) from the user's
    /// files under `root`.
    pub fn load(root: &std::path::Path) -> State {
        let picture = |name: &str| {
            crate::scene::picture(&root.join(format!("game/data/textures/{name}.sst")))
        };
        let state =
            State { pictures: [picture("raindrop"), picture("snowflake")], ..State::default() };
        assert!(state.storms.is_empty(), "fair weather");
        assert_eq!(state.seen, 0, "nothing seen");
        state
    }

    /// One frame: makes what the triggers showed since the last one, then runs the storms and
    /// the fires by the whole physics ticks in `elapsed`.
    pub fn feed(
        &mut self,
        effects: &mut Effects<'_>,
        (library, spawned): (&crate::effects::Library, &mut u32),
        (world, player, elapsed): (&game::world::World<'_>, u8, f32),
        on_units: &mut crate::unit_effects::State,
    ) {
        let seen = (world, player);
        crate::breath::feed(effects, (library, &mut *spawned), seen, &mut self.breaths);
        let kinds = library.kinds.as_slice();
        let (shown, made) = world.shown_graphics();
        let fresh = usize::try_from(made.wrapping_sub(self.seen)).unwrap_or(usize::MAX);
        let kept = usize::try_from(made).unwrap_or(usize::MAX).min(game::shown_graphics::SHOWN_MAX);
        for graphic in shown.skip(kept.saturating_sub(fresh)) {
            let Ok(record) = u16::try_from(graphic.record) else { continue };
            let to = (&mut *effects, &mut *spawned, &mut *on_units);
            self.show(to, library, (world, player), (record, graphic.place));
        }
        self.seen = made;
        self.carry += elapsed;
        let mut ripples = Vec::new();
        for _ in 0..TICKS_PER_FRAME_MAX {
            if self.carry < TICK_MILLISECONDS {
                break;
            }
            self.carry -= TICK_MILLISECONDS;
            self.tick(kinds, world, &mut ripples);
        }
        self.carry = self.carry.min(TICK_MILLISECONDS);
        let sees = |x: f32, y: f32| crate::effects::in_sight(world.map(), player, (x, y));
        for (storm, _, shown) in &mut self.storms {
            let (x, y) = storm.middle();
            *shown = sees(x, y);
        }
        for at in ripples {
            if sees(at[0], at[1]) && kinds.len() > usize::from(view::weather::RIPPLE_RECORD) {
                let record = view::weather::RIPPLE_RECORD;
                crate::effects::burst(effects, (kinds, &mut *spawned), record, at, 1.0);
            }
        }
        self.burning.retain(|(unit, _)| world.unit(*unit).is_some_and(|u| u.alive));
        for &(unit, record) in &self.burning {
            let Some(unit) = world.unit(unit).filter(|u| !u.held && sees(u.x, u.y)) else {
                continue;
            };
            crate::effects::keep_damage(effects, library, world, (unit, record));
        }
        assert!(self.storms.len() <= STORMS_MAX, "bounded");
        assert!(self.burning.len() <= KEPT_MAX, "a bounded list");
    }

    /// Hands the damage effects on unit `old` to `new` (`EEEffect::ReplaceUnit` 004f9a02).
    pub fn replace_unit(&mut self, (old, new): (u32, u32)) {
        assert_ne!(old, new, "a replacement is another unit");
        for (unit, _) in self.burning.iter_mut().filter(|(unit, _)| *unit == old) {
            *unit = new;
        }
        assert!(self.burning.iter().all(|(unit, _)| *unit != old), "none left on the old unit");
    }

    /// Makes record `record` at `place`.
    fn show(
        &mut self,
        (effects, spawned, on_units): (&mut Effects<'_>, &mut u32, &mut crate::unit_effects::State),
        library: &crate::effects::Library,
        (world, player): (&game::world::World<'_>, u8),
        (record, place): (u16, game::shown_graphics::Place),
    ) {
        use game::shown_graphics::Place;
        let kinds = library.kinds.as_slice();
        let Some(kind) = kinds.get(usize::from(record)).copied() else { return };
        *spawned = spawned.wrapping_add(1);
        let seed = spawned.wrapping_mul(0x9e37_79b9);
        match place {
            Place::Tiles { least, greatest, tiles } => {
                if matches!(kind, Kind::Weather(_)) && self.storms.len() < STORMS_MAX {
                    let storm = Storm::new(record, (least, greatest), tiles, seed);
                    let drops = vec![Drop::default(); view::weather::DROPS_MAX];
                    self.storms.push((storm, drops, false));
                    self.stormed = self.stormed.wrapping_add(1);
                    self.numbers.push(self.stormed);
                }
            }
            Place::Tile { x, y } => {
                // The tile's middle at its lowest corner, or at 0 over water (classes 1, 10).
                let at = (f32::from(x) + 0.5, f32::from(y) + 0.5);
                let (tx, ty) = (u32::from(x), u32::from(y));
                let Some(tile) = world.map().tile(tx, ty) else { return };
                let wet = [1, 10].contains(&tile.class);
                let z = if wet { 0.0 } else { world.map().lowest(tx, ty) };
                if crate::effects::in_sight(world.map(), player, at) {
                    crate::effects::burst(effects, (kinds, spawned), record, [at.0, at.1, z], 1.0);
                }
            }
            Place::Unit { id, next } => {
                let Some(unit) = world.unit(id).filter(|u| u.alive) else { return };
                let aim = crate::effects::aim_point(world, unit);
                match kind {
                    Kind::Damaged { .. } | Kind::Smoke { .. } => {
                        if self.burning.len() < KEPT_MAX && !self.burning.contains(&(id, record)) {
                            self.burning.push((id, record));
                        }
                    }
                    Kind::Model(model)
                        if matches!(model.look, view::model_effects::Look::OnUnit(_)) =>
                    {
                        on_units.put(library, world, (id, record));
                    }
                    Kind::None => {}
                    _ if !crate::effects::in_sight(world.map(), player, (unit.x, unit.y)) => {}
                    _ => {
                        // Between this unit and the next for what runs along a line; a
                        // lightning at the unit's aim point; the rest at its place.
                        let end = next.and_then(|n| world.unit(n));
                        let to = end.map_or(aim, |e| crate::effects::aim_point(world, e));
                        let along = matches!(
                            kind,
                            Kind::Muzzle(_)
                                | Kind::Model(view::model_effects::ModelKind {
                                    look: view::model_effects::Look::Tracer { .. },
                                    ..
                                })
                        );
                        let lit = matches!(kind, Kind::Sprite(sprite) if sprite.lift > 0.0);
                        let at = if along {
                            crate::model_effects::mount_point(world, unit)
                        } else if lit {
                            aim
                        } else {
                            crate::effects::unit_place(world, unit)
                        };
                        let velocity = if along && end.is_some() {
                            core::array::from_fn(|i| to[i] - at[i])
                        } else {
                            [0.0; 3]
                        };
                        let scale = crate::effects::unit_scale(world, unit);
                        let spawn = Spawn { kind: record, at, velocity, scale, seed };
                        effects.spawn_on(kinds, spawn, id);
                    }
                }
            }
        }
        assert!(self.storms.len() <= STORMS_MAX, "a bounded list");
        assert!(self.burning.len() <= KEPT_MAX, "a bounded list");
    }

    /// One physics tick of the storms, whose rain leaves `ripples`.
    fn tick(
        &mut self,
        kinds: &[Kind],
        world: &game::world::World<'_>,
        ripples: &mut Vec<[f32; 3]>,
    ) {
        let map = world.map();
        let corner = |x: u32, y: u32| {
            let wet = map.tile(x, y).is_some_and(|t| [1, 10].contains(&t.class));
            #[allow(clippy::cast_precision_loss, reason = "a map's tiles")]
            let height = map.height_at(x as f32, y as f32).unwrap_or(0.0);
            (height, wet)
        };
        let before = self.storms.len();
        let numbers = std::mem::take(&mut self.numbers);
        assert_eq!(numbers.len(), before, "a number a storm");
        let mut each = numbers.into_iter();
        self.storms.retain_mut(|(storm, drops, _)| {
            let number = each.next().expect("a number a storm");
            let Some(Kind::Weather(kind)) = kinds.get(usize::from(storm.record)) else {
                return false;
            };
            let lives =
                storm.tick((kind, world.speed()), drops, &corner, &mut |at| ripples.push(at));
            self.numbers.extend(lives.then_some(number));
            lives
        });
        assert!(self.storms.len() <= before, "storms only end");
        assert!(ripples.iter().all(|r| r.iter().all(|v| v.is_finite())), "places");
    }

    /// The storms now raining or snowing, as they are heard.
    pub fn heard(&self, kinds: &[Kind]) -> Vec<crate::storm_sounds::Heard> {
        assert_eq!(self.numbers.len(), self.storms.len(), "a number a storm");
        let heard: Vec<_> = self
            .storms
            .iter()
            .zip(&self.numbers)
            .filter_map(|((storm, ..), number)| {
                let Some(Kind::Weather(kind)) = kinds.get(usize::from(storm.record)) else {
                    return None;
                };
                let (at, age) = (storm.middle(), storm.age());
                Some(crate::storm_sounds::Heard { storm: *number, at, age, sounds: kind.sounds })
            })
            .collect();
        assert!(heard.len() <= STORMS_MAX, "a bounded list");
        heard
    }

    /// Draws the storms the person sees into `list`.
    pub fn draw<'t>(
        &'t self,
        kinds: &[Kind],
        camera: &view::scene::Camera,
        list: &mut render::command::List<'_, '_, 't>,
        (vertices, indices): (&mut [render::raster::Vertex], &mut [u16]),
    ) {
        for (storm, drops, _) in self.storms.iter().filter(|(.., shown)| *shown) {
            let Some(Kind::Weather(kind)) = kinds.get(usize::from(storm.record)) else { continue };
            let picture = self.pictures[usize::from(kind.snow)].as_ref();
            let picture = picture.map(|(width, height, texels)| render::raster::Texture {
                width: *width,
                height: *height,
                texels,
                levels: &[],
            });
            let falling = &drops[..storm.falling() as usize];
            let room = (&mut *vertices, &mut *indices);
            let drawn = view::weather::draw((kind, falling), picture.as_ref(), camera, list, room);
            assert!(drawn as usize <= falling.len(), "each drop once at most");
        }
        assert!(self.storms.len() <= STORMS_MAX, "a bounded list");
    }
}

#[cfg(test)]
mod tests {
    use view::effects::{Effects, Emitter, Kind, Particle, Spawn};
    use view::weather::{Drop, Storm};

    /// Records `shown`, and the storms of `state` when `storms`, from above into `list`.
    fn record_scene<'t>(
        (state, library): (&'t super::State, &'t crate::effects::Library),
        shown: &[Particle],
        storms: bool,
        list: &mut render::command::List<'_, '_, 't>,
    ) {
        let kinds = library.kinds.as_slice();
        let camera = view::scene::Camera::top_down((8.0, 10.0, 0.0), 0.5);
        let sun = view::model::Sun::UNITS;
        let mut vertices =
            vec![render::raster::Vertex::default(); view::effects::BATCH_VERTICES_MAX];
        let mut indices = vec![0u16; view::model::MODEL_INDICES_MAX];
        list.clear(0x0020_3040, 1.0);
        if storms {
            state.draw(kinds, &camera, list, (&mut vertices, &mut indices));
        }
        let texture = |record: u16, frame: u32| library.texture(record, frame);
        let room = (vertices.as_mut_slice(), indices.as_mut_slice());
        view::effects::draw((shown, None), (kinds, &texture), &camera, list, room);
        let shape = |record: u16| library.shape(record);
        let shown = (shown, [].as_slice(), None);
        view::model_effects::draw(shown, kinds, &shape, &camera, &sun, list, &mut indices);
    }

    /// The user's rain (record 84), snow (172), fire trail (22), winter breath
    /// (86), Pulse Cannon shot (156), blast wave (203) and flies (42), each some way through its
    /// life, drawn from above through software and each GPU that starts: software draws each of
    /// them by itself, and the GPUs agree within the other effects' limits. Skips without `game/`.
    #[test]
    fn the_triggered_effects_draw_alike_in_software_and_on_the_gpu() {
        use crate::opengl::tests::{Gpu, both, difference};
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        if !root.join("game/data/db/dbgfxeffects.dat").exists() {
            return;
        }
        let library = crate::effects::Library::load(&root);
        let kinds = library.kinds.as_slice();
        let mut state = super::State::load(&root);
        assert!(state.pictures.iter().all(Option::is_some), "the drops' textures load");
        for record in [84u16, 172] {
            let Some(Kind::Weather(kind)) = kinds.get(usize::from(record)) else {
                panic!("a storm's record")
            };
            let mut storm = Storm::new(record, ((4, 4), (11, 11)), 64, 9);
            let mut drops = vec![Drop::default(); view::weather::DROPS_MAX];
            for _ in 0..400 {
                storm.tick((kind, 1.0), &mut drops, &|_, _| (0.0, false), &mut |_| {});
            }
            assert!(storm.falling() > 20, "falling");
            state.storms.push((storm, drops, true));
        }
        let (mut particles, mut emitters) =
            (vec![Particle::default(); 64], vec![Emitter::default(); 8]);
        let mut effects = Effects::new(&mut particles, &mut emitters);
        let first = |wanted: &dyn Fn(&Kind) -> bool| {
            let found = kinds.iter().position(wanted).expect("a record of the kind");
            u16::try_from(found).expect("a record's position")
        };
        let blood = first(&|k| matches!(k, Kind::Sprite(s) if s.blood));
        let look = |k: &Kind| if let Kind::Model(m) = k { Some(m.look) } else { None };
        let shells = first(&|k| {
            matches!(look(k), Some(view::model_effects::Look::Tracer { blended: true, .. }))
        });
        let cases = [
            (22u16, 7.0f32),
            (86, 8.0),
            (156, 6.0),
            (203, 9.5),
            (42, 7.0),
            (blood, 8.5),
            (shells, 6.0),
        ];
        for (record, x) in cases {
            let spawn = Spawn {
                kind: record,
                at: [x, 10.0, 0.5],
                velocity: [2.0, -1.0, 0.0],
                scale: 1.0,
                seed: u32::from(record),
            };
            assert_eq!(effects.spawn(kinds, spawn), 1, "record {record} is made");
        }
        effects.update(kinds, 60.0, &|_, _| Some((0.0, [0.0, 0.0, 1.0])));
        assert_eq!(effects.particles().len(), cases.len(), "all alive");
        let lit =
            |pixels: &[u32]| pixels.iter().filter(|p| **p & 0x00ff_ffff != 0x0020_3040).count();
        let shown = effects.particles();
        for alone in 0..=shown.len() {
            let one = shown.get(alone..alone + 1).unwrap_or(&[]);
            let (software, _) = both(Gpu::OpenGl, (160, 120), &|list| {
                record_scene((&state, &library), one, one.is_empty(), list)
            });
            let record = one.first().map(|p| p.kind);
            eprintln!("record {record:?}: {} pixels", lit(&software));
            assert!(lit(&software) > 0, "record {record:?} (the storms without one) draws");
        }
        let gpus = [Gpu::OpenGl, Gpu::Metal];
        for gpu in gpus.into_iter().take(if cfg!(target_os = "macos") { 2 } else { 1 }) {
            let (software, drawn) =
                both(gpu, (160, 120), &|list| record_scene((&state, &library), shown, true, list));
            assert!(lit(&software) > 100, "{} pixels drawn over", lit(&software));
            let Some(drawn) = drawn else { continue };
            let (largest, mean, share) = difference(&software, &drawn, 16);
            eprintln!("{gpu:?} triggered effects: max {largest}, mean {mean:.3}, {share:.4}");
            assert!(mean < 1.0 && share < 0.02, "the GPU draws them as software does");
        }
    }
}
