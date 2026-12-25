//! Models loaded while a game runs. A game loads, before it starts, the model of every class its
//! units, its triggers and the tech tree lead to (`scene::Units`), so nothing here should ever
//! happen. But a unit with no model loaded is nothing but a health bar over bare ground, as most
//! units trained from a building laid in play were until 2026-12-20. So each tick the world's
//! units are asked for a class the load did not foresee, and its model is read then, with all it
//! leads to. What was loaded already keeps its place in memory (`scene::Units::with_classes`),
//! so the GPU's textures and the retained meshes stay good.
//!
//! The grown units, and the lists that point into them, are kept for the rest of the process,
//! which plays one game: they are small, since the files and the pictures are shared, and each
//! growth takes at least one class that no growth takes again.

use std::collections::BTreeSet;

use crate::scene::{Models, Units};

/// Words of a bit a class.
const WORDS: usize = game::classes::CLASS_COUNT_MAX.div_ceil(64);

const _: () = assert!(WORDS * 64 >= game::classes::CLASS_COUNT_MAX, "a bit for every class");

/// The watch on the running world's classes.
#[derive(Debug)]
pub struct Watch {
    /// A bit for each class to load when a unit of it is there: one with a model to draw that is
    /// not loaded and was not tried.
    wanted: [u64; WORDS],
    /// The world as last looked at: its tick and its unit slots.
    looked: Option<(u32, usize)>,
    /// Each class a unit of the world had and no load foresaw, with the tick it was met at, and
    /// whether its model loaded then.
    pub met: Vec<(u32, u16, bool)>,
}

impl Watch {
    /// Watches for the classes `units` has no model of.
    pub fn new(units: Option<&Units>) -> Watch {
        let mut watch = Watch { wanted: [0; WORDS], looked: None, met: Vec::new() };
        units.iter().for_each(|u| watch.want(u));
        assert!(watch.met.is_empty(), "nothing met yet");
        assert!(watch.looked.is_none(), "no world seen yet");
        watch
    }

    /// Takes the classes to watch for from `units`, but those already tried.
    fn want(&mut self, units: &Units) {
        self.wanted = [0; WORDS];
        let tried = |class: &u16| self.met.iter().any(|(_, met, _)| met == class);
        let missing = units.drawable.iter().filter(|c| !units.by_class.contains_key(c));
        for class in missing.filter(|c| !tried(c)) {
            self.wanted[usize::from(*class) / 64] |= 1 << (class % 64);
        }
        let count: u32 = self.wanted.iter().map(|w| w.count_ones()).sum();
        assert!(count as usize <= units.drawable.len(), "only classes with a model");
        assert!(self.met.iter().all(|(_, c, _)| !self.wants(*c)), "each tried once");
    }

    fn wants(&self, class: u16) -> bool {
        self.wanted.get(usize::from(class) / 64).is_some_and(|w| w >> (class % 64) & 1 != 0)
    }

    /// The classes of `world`'s units, the dead still lying there and those inside others
    /// included, that a model is wanted for.
    pub fn unforeseen(&self, world: &game::world::World<'_>) -> BTreeSet<u16> {
        let there = world.units().iter().filter(|u| u.alive || u.corpse > 0);
        let found: BTreeSet<u16> = there.map(|u| u.class).filter(|c| self.wants(*c)).collect();
        assert!(found.len() <= game::classes::CLASS_COUNT_MAX, "a class at most once");
        assert!(found.iter().all(|c| self.wants(*c)), "only those wanted");
        found
    }

    /// The units to draw from now on, when `world` has come to hold a class `units` has no model
    /// of; `None` while it holds none, which is the rule.
    fn grown(
        &mut self,
        root: &std::path::Path,
        units: &Units,
        world: &game::world::World<'_>,
    ) -> Option<Units> {
        let now = Some((world.tick(), world.units().len()));
        if self.looked == now {
            return None;
        }
        self.looked = now;
        let found: Vec<u16> = self.unforeseen(world).into_iter().collect();
        if found.is_empty() {
            return None;
        }
        let grown = units.with_classes(root, &found);
        let loaded = |c: &u16| grown.as_ref().is_ok_and(|g| g.by_class.contains_key(c));
        self.met.extend(found.iter().map(|c| (world.tick(), *c, loaded(c))));
        eprintln!("models loaded late at tick {}: classes {found:?}", world.tick());
        if let Err(e) = &grown {
            eprintln!("models loaded late: {e}");
        }
        self.want(grown.as_ref().unwrap_or(units));
        assert!(found.iter().all(|c| !self.wants(*c)), "each class tried once");
        assert!(self.met.len() <= game::classes::CLASS_COUNT_MAX, "a class at most once");
        grown.ok()
    }

    /// Loads the models of the classes `world` has come to hold that were not loaded, and gives
    /// them to all that draws or measures by them: `units`, the `models` the scene draws, the
    /// person's `selection` and the camera's `points`. Whether any was loaded.
    pub fn follow<'a>(
        &mut self,
        (root, world): (&std::path::Path, Option<&game::world::World<'_>>),
        units: &mut Option<&'a Units>,
        models: &mut Models<'a>,
        (selection, points): (&mut crate::select::Selection, &mut crate::focus_points::FocusPoints),
    ) -> bool {
        let (Some(world), Some(held)) = (world, *units) else { return false };
        let Some(grown) = self.grown(root, held, world) else { return false };
        let before = models.models.len();
        let grown: &'static Units = Box::leak(Box::new(grown));
        let levels = crate::scene::image_level_textures(grown).leak();
        let (parsed, images) = (
            crate::scene::models_of(grown).leak(),
            crate::scene::textures_of(grown, levels).leak(),
        );
        *models = Models {
            models: parsed,
            images,
            skins: &grown.skins,
            lod_scales: &grown.lod_scales,
            mip_biases: &grown.mip_biases,
            alpha_references: &grown.alpha_references,
            ..*models
        };
        selection.bar_heights = crate::scene::bar_heights(grown, parsed);
        selection.pick_boxes = crate::scene::pick_boxes(grown, parsed);
        *points = crate::focus_points::FocusPoints::load(Some(grown), parsed);
        *units = Some(grown);
        assert!(models.models.len() >= before, "models are only added");
        assert_eq!(models.models.len(), models.lod_scales.len(), "looks for every model");
        true
    }

    /// `report`, or with `strict` (an endurance run) an error when a class was met that no load
    /// foresaw, so that a run which would have drawn nothing in its place cannot pass.
    pub fn judged(&self, report: String, strict: bool) -> Result<String, String> {
        assert!(self.met.windows(2).all(|w| w[0].0 <= w[1].0), "in the order they were met");
        if self.met.is_empty() || !strict {
            return Ok(report);
        }
        let names: Vec<String> =
            self.met.iter().map(|(tick, class, _)| format!("{class} at tick {tick}")).collect();
        assert!(!names.is_empty(), "some were met");
        Err(format!("{report}\nclasses met with no model loaded: {}", names.join(", ")))
    }
}

#[cfg(test)]
mod tests {
    use super::Watch;

    /// Eight seats on a huge Continental map from the sixth epoch, as `cargo endurance` plays.
    const EIGHT: &str = "map=0;size=4;start=5;end=13;resources=2;victory=1;wonders=3;\
        population=1200;variant=0;difficulty=1;speed=1;seed=2024;\
        lobby=0.000000.5,5,5,5,5,5,5,5.11111111;\
        slots=H.0.0.0/C.1.1.0/C.2.2.0/C.3.3.0/C.4.4.0/C.5.5.0/C.6.6.0/C.7.7.0";
    /// Ten minutes of game time: long enough for buildings to be laid and to train.
    const TICKS: u32 = 12_000;

    fn eight() -> Option<(std::path::PathBuf, crate::skirmish::Skirmish)> {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        if !root.join("game/data/db/dbobjects.dat").exists() {
            eprintln!("no game data; skipping");
            return None;
        }
        let settings = crate::setup::Settings::parse(EIGHT).unwrap();
        let choices = crate::skirmish::choices(&root).unwrap();
        let skirmish = crate::skirmish::build(&root, &settings, &choices).unwrap();
        Some((root, skirmish))
    }

    /// Eight computer players for ten minutes: no unit is ever of a class whose model the start
    /// did not load, asked every second. Fails if the load at the start misses a class that play
    /// comes to.
    #[test]
    fn eight_players_meet_no_class_without_its_model() {
        let Some((root, skirmish)) = eight() else { return };
        let units = crate::scene::Units::generated(&root, &skirmish).unwrap();
        let watch = Watch::new(Some(&units));
        let mut simulation = crate::sim::Sim::generated(&root, skirmish).unwrap();
        let mut world = simulation.world().unwrap();
        let data = crate::sim::computer_data(&root).unwrap();
        let medium = game::computer::Difficulty::Medium;
        let mut computers = crate::sim::computers_for((&world, &data), 0, medium);
        let mut classes = std::collections::BTreeSet::new();
        for tick in 0..TICKS {
            world.step_with(&mut |w| computers.step(w));
            if tick % 20 == 0 {
                let missed = watch.unforeseen(&world);
                assert!(missed.is_empty(), "no model at tick {tick}: classes {missed:?}");
                classes.extend(world.units().iter().filter(|u| u.alive).map(|u| u.class));
            }
        }
        eprintln!("{} classes met", classes.len());
        assert!(classes.len() > 40, "a game worth watching: {} classes", classes.len());
    }

    /// A class no load foresaw is loaded when a unit of it appears, and what was loaded before
    /// keeps its places, so no GPU texture or retained mesh goes stale. The load is made to miss
    /// one here: the Barracks's soldiers of a map loaded without them.
    #[test]
    fn a_class_no_load_foresaw_is_loaded_when_met() {
        let Some((root, skirmish)) = eight() else { return };
        let colours = vec![[1.0f32; 3]; 17];
        let units = crate::scene::Units::placing(&root, Vec::new(), colours, &[]).unwrap();
        let mut simulation = crate::sim::Sim::generated(&root, skirmish).unwrap();
        let mut world = simulation.world().unwrap();
        let models = crate::scene::models_of(&units);
        let levels = crate::scene::image_level_textures(&units);
        let images = crate::scene::textures_of(&units, &levels);
        let mut shown = crate::scene::Models::of(&models, &images, Some(&units));
        let (before, pictures) = (models.len(), images.len());
        let citizen = game::units::CITIZEN;
        assert!(!units.by_class.contains_key(&citizen), "not loaded at first");
        let mut watch = Watch::new(Some(&units));
        assert!(watch.unforeseen(&world).contains(&citizen), "the players have citizens");
        let mut held = Some(&units);
        let mut selection = crate::select::Selection::new(1);
        let mut points = crate::focus_points::FocusPoints::default();
        let root = root.as_path();
        let mut follow = |world: &game::world::World<'_>| {
            let measures = (&mut selection, &mut points);
            watch.follow((root, Some(world)), &mut held, &mut shown, measures)
        };
        assert!(follow(&world), "loaded");
        assert!(!follow(&world), "once");
        world.step();
        assert!(!follow(&world), "and no more the next tick");
        let grown = held.unwrap();
        assert!(watch.unforeseen(&world).is_empty(), "every class has its model");
        assert!(grown.by_class.contains_key(&citizen) && !selection.bar_heights.is_empty());
        assert!(shown.models.len() > before && shown.images.len() > pictures, "added");
        assert!(watch.judged(String::new(), false).is_ok(), "a game plays on");
        assert!(watch.judged(String::new(), true).is_err(), "an endurance run fails");
        for (old, new) in images.iter().zip(shown.images) {
            assert_eq!(old.texels.as_ptr(), new.texels.as_ptr(), "a picture stays where it was");
        }
    }
}
