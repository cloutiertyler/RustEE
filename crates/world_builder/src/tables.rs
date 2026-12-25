//! The rules: every table a world borrows, from the user's databases, models, scripts and
//! civilization files, each read by `game`'s own reader.

use crate::files::{self, database};
use game::classes::{CLASS_COUNT_MAX, Class};
use game::computer::{ATTRIBUTE_COUNT, Attribute, Roster};
use game::effects::{EFFECT_COUNT_MAX, EVENT_COUNT_MAX, EVENT_EFFECTS_MAX, SET_WORDS};
use game::world::Rules;
use std::collections::BTreeMap;
use std::path::Path;

/// Area effect templates one game holds at most, by id.
const AREAS_MAX: usize = 256;
/// Unit upgrades the table holds at most.
const UPGRADES_MAX: usize = 1024;

/// The computer players' attributes (`dbcpbehavior`), by id.
pub type Attributes = Box<[Attribute; ATTRIBUTE_COUNT]>;

/// Everything a world borrows but its storage.
pub struct Tables {
    /// The unit classes, with their animations, behavior groups, powers and whether each is an
    /// animal (`dbanimals`).
    pub classes: Vec<Class>,
    pub combat: game::combat::Tables,
    /// The tech tree (`dbtechtree`), every tech in use, sorted by id.
    pub techs: Vec<game::techs::Tech>,
    /// Each terrain's class (`dbterrain`), by position.
    pub terrain_classes: Vec<u8>,
    /// The cliff sets (`dbcliffterrain`), which a scenario's map is restored with.
    pub cliff_sets: game::cliffs::CliffSets,
    /// The unit sets (`dbunitset`, a class bitset each), whether each lists nothing, and the
    /// area effect templates (`dbareaeffect`, by id).
    pub sets: Vec<[u64; SET_WORDS]>,
    pub listless: Vec<bool>,
    pub areas: Vec<game::effects::Area>,
    /// The calamity classes (`dbcalamity`, by position) prophets cast.
    pub calamities: Vec<game::calamity::Class>,
    /// Unit upgrades (`dbupgrade`, by position) and each stat's times (`dbworld` 57 to 72).
    pub upgrades: Vec<game::upgrades::Upgrade>,
    pub upgrade_times: Vec<(u32, u32)>,
    /// Every graphic's animations (`dbgraphics`, by position), which tech effect kind 6 installs
    /// with the graphic (`game::media`).
    pub graphics: Vec<game::animation::Animations>,
    /// Each graphic effect's type (`dbgfxeffects`, by position).
    pub graphic_effects: Vec<i32>,
    /// The effects techs and events run (`dbeffects`, `dbevents`), each event's positions back
    /// to back.
    pub effects: Vec<game::effects::Effect>,
    pub events: Vec<game::effects::Event>,
    pub event_effects: Vec<u16>,
    /// The civilization categories (`dbcivilization`), and the civilization files by lowercase
    /// name.
    pub categories: Vec<game::civilization::Category>,
    pub civilizations: BTreeMap<String, Vec<u8>>,
    pub attributes: Attributes,
    pub roster: Roster,
    /// The unit AI scripts and stances (`crate::scripts`), kept for the process.
    pub behaviors: game::behavior::Behaviors<'static>,
    /// Every graphic's turrets and models, kept for the process.
    pub turrets: &'static game::turrets::Table,
    pub models: &'static game::models::Table<'static>,
    /// The animal records herds read (`dbanimals`).
    pub animals: Vec<game::herds::Animal>,
}

impl std::fmt::Debug for Tables {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Tables")
            .field("classes", &self.classes.len())
            .field("techs", &self.techs.len())
            .finish_non_exhaustive()
    }
}

impl Tables {
    /// Reads every table under `root`, the earthquake's damage scaled by `damage_factor` (the
    /// game variant's, `game::variant::Factors::calamity_damage`).
    pub fn load(root: &Path, damage_factor: f32) -> Result<Tables, String> {
        let objects = database(root, "dbobjects.dat")?;
        let world = database(root, "dbworld.dat")?;
        let graphics = database(root, "dbgraphics.dat")?;
        let animal_records = database(root, "dbanimals.dat")?;
        let mut classes = vec![Class::default(); CLASS_COUNT_MAX];
        let count =
            game::classes::load(&objects, &mut classes).map_err(|e| format!("dbobjects: {e:?}"))?;
        assert!(count > 0, "dbobjects holds classes");
        game::classes::mark_animals(&animal_records, &mut classes)
            .map_err(|e| format!("dbanimals: {e:?}"))?;
        let techs = techs(root)?;
        game::classes::mark_powers(&objects, &techs, &mut classes)
            .map_err(|e| format!("dbobjects powers: {e:?}"))?;
        let behaviors = crate::scripts::behaviors(root, &objects, &mut classes)?;
        let (effects, events, event_effects) = effects(root)?;
        let turrets = crate::turrets::cached(root, &graphics, (&classes, &effects))?;
        let models = crate::model_table::cached(root, &graphics, &classes)?;
        let animations = animations(&graphics, &mut classes)?;
        let combat = game::combat::Tables::load(
            &database(root, "dbweapontohit.dat")?,
            &database(root, "dbfamily.dat")?,
            &world,
        )
        .map_err(|e| format!("tables: {e:?}"))?;
        let (sets, listless, areas) = catalog(root, &classes)?;
        let (upgrades, upgrade_times) = upgrades(root, &world)?;
        let (categories, civilizations) = civilizations(root)?;
        let roster = Roster::named(&objects)?;
        assert!(usize::from(roster.citizen) < classes.len(), "the roster's classes exist");
        assert_ne!(roster.citizen, roster.town_center, "a roster from the data");
        Ok(Tables {
            classes,
            combat,
            techs,
            terrain_classes: terrain_classes(&database(root, "dbterrain.dat")?)?,
            cliff_sets: cliff_sets(root)?,
            sets,
            listless,
            areas,
            calamities: calamities(root, damage_factor)?,
            upgrades,
            upgrade_times,
            graphics: animations,
            graphic_effects: graphic_effects(root)?,
            effects,
            events,
            event_effects,
            categories,
            civilizations,
            attributes: attributes(root)?,
            roster,
            behaviors,
            turrets,
            models,
            animals: animals(&animal_records)?,
        })
    }

    /// The rules a world borrows.
    pub fn rules(&self) -> Rules<'_> {
        assert!(!self.classes.is_empty(), "classes loaded");
        assert!(!self.techs.is_empty(), "the tech tree has epochs");
        Rules {
            classes: &self.classes,
            combat: &self.combat,
            techs: &self.techs,
            catalog: game::effects::Catalog {
                effects: &self.effects,
                events: &self.events,
                event_effects: &self.event_effects,
                sets: &self.sets,
                listless: &self.listless,
                areas: &self.areas,
                calamities: &self.calamities,
                upgrades: &self.upgrades,
                upgrade_times: &self.upgrade_times,
                graphics: &self.graphics,
                graphic_effects: &self.graphic_effects,
            },
        }
    }

    /// Lends a new world what it reads besides its rules: the scripts its units run from the
    /// start, the turrets and models, and the range computer players' units answer within.
    pub fn lend<'a>(&'a self, world: &mut game::world::World<'a>) {
        assert_eq!(world.units().len(), 0, "before a unit is made");
        world.set_behaviors(self.behaviors);
        world.set_turrets(self.turrets);
        world.set_models(self.models);
        world.set_retaliation_range(&self.attributes);
        assert!(!self.behaviors.tables.is_empty(), "scripts for the units");
    }

    /// The powers' codes of the civilization named `name`, if a file has that name, whatever
    /// its case, and reads.
    pub fn civilization(&self, name: &str) -> Option<Vec<u16>> {
        let powers = powers_of(name, &self.civilizations)?;
        let codes: Vec<u16> =
            powers.iter().map(|p| game::civilization_record::pack(p.category, p.slot)).collect();
        assert!(codes.len() <= game::civilization::POWERS_MAX, "a bounded list");
        assert_eq!(codes.len(), powers.len(), "a code a power");
        Some(codes)
    }
}

/// The powers of the civilization named `name` among `files` (by lowercase name), if a file has
/// that name and reads.
pub fn powers_of(
    name: &str,
    files: &BTreeMap<String, Vec<u8>>,
) -> Option<Vec<game::civilization::Power>> {
    let bytes = files.get(&name.to_lowercase())?;
    let parsed = game::civilization::Civilization::parse(bytes).ok()?;
    let powers: Vec<game::civilization::Power> = parsed.powers().collect();
    assert!(powers.len() <= game::civilization::POWERS_MAX, "a bounded list");
    assert!(!name.is_empty(), "a name to look for");
    Some(powers)
}

/// The tech tree, sorted by id (`game::techs::load`).
fn techs(root: &Path) -> Result<Vec<game::techs::Tech>, String> {
    let mut techs = vec![game::techs::Tech::default(); game::techs::TECH_COUNT_MAX];
    let used = game::techs::load(&database(root, "dbtechtree.dat")?, &mut techs)
        .map_err(|e| format!("techs: {e:?}"))?;
    techs.truncate(used as usize);
    assert!(techs.len() <= game::techs::TECH_COUNT_MAX, "a bounded tree");
    assert!(!techs.is_empty(), "the tech tree has epochs");
    Ok(techs)
}

/// Effects, events, and each event's effect positions back to back.
type EffectTables = (Vec<game::effects::Effect>, Vec<game::effects::Event>, Vec<u16>);

fn effects(root: &Path) -> Result<EffectTables, String> {
    let mut effects = vec![game::effects::Effect::default(); EFFECT_COUNT_MAX];
    let mut events = vec![game::effects::Event::default(); EVENT_COUNT_MAX];
    let mut positions = vec![0u16; EVENT_EFFECTS_MAX];
    game::effects::load_effects(&database(root, "dbeffects.dat")?, &mut effects)
        .map_err(|e| format!("dbeffects: {e:?}"))?;
    let table = database(root, "dbevents.dat")?;
    game::effects::load_events(&table, &mut events, &mut positions)
        .map_err(|e| format!("dbevents: {e:?}"))?;
    assert_eq!(effects.len(), EFFECT_COUNT_MAX, "positions index the table directly");
    assert!(positions.iter().all(|e| usize::from(*e) < EFFECT_COUNT_MAX), "lists into it");
    Ok((effects, events, positions))
}

/// Each class's animations, from its graphic, and every graphic's, by position.
fn animations(
    graphics: &[u8],
    classes: &mut [Class],
) -> Result<Vec<game::animation::Animations>, String> {
    use game::animation::{ANIMATIONS, Animation, GRAPHIC_COUNT_MAX};
    let animated =
        game::animation::load(graphics, classes).map_err(|e| format!("dbgraphics: {e:?}"))?;
    let mut animations = vec![[Animation::default(); ANIMATIONS]; GRAPHIC_COUNT_MAX];
    let count = game::animation::load_graphics(graphics, &mut animations)
        .map_err(|e| format!("dbgraphics: {e:?}"))?;
    animations.truncate(count as usize);
    assert!(animated as usize <= classes.len(), "animations for classes that exist");
    assert!(animations.len() <= GRAPHIC_COUNT_MAX, "a bounded table");
    Ok(animations)
}

/// The unit sets, whether each lists nothing, and the area effect templates.
type CatalogTables = (Vec<[u64; SET_WORDS]>, Vec<bool>, Vec<game::effects::Area>);

fn catalog(root: &Path, classes: &[Class]) -> Result<CatalogTables, String> {
    let mut sets = vec![[0u64; SET_WORDS]; game::effects::UNIT_SET_COUNT_MAX];
    let mut scratch = sets.clone();
    let unit_sets = database(root, "dbunitset.dat")?;
    let found = game::effects::load_sets(&unit_sets, classes, &mut sets, &mut scratch)
        .map_err(|e| format!("dbunitset: {e:?}"))?;
    sets.truncate(found as usize);
    let mut listless = vec![false; sets.len()];
    let flagged = game::effects::load_listless(&unit_sets, &mut listless)
        .map_err(|e| format!("dbunitset: {e:?}"))?;
    assert_eq!(flagged, found, "a flag per set");
    let mut areas = vec![game::effects::Area::default(); AREAS_MAX];
    game::effects::load_areas(&database(root, "dbareaeffect.dat")?, &mut areas)
        .map_err(|e| format!("dbareaeffect: {e:?}"))?;
    assert!(areas.iter().all(|a| a.radius >= 0.0), "reaches are not negative");
    assert!(areas.iter().any(|a| a.kind != 0), "some template loaded");
    Ok((sets, listless, areas))
}

/// The upgrade records and each stat's times.
type UpgradeTables = (Vec<game::upgrades::Upgrade>, Vec<(u32, u32)>);

/// The unit upgrades and each stat's times.
fn upgrades(root: &Path, world: &[u8]) -> Result<UpgradeTables, String> {
    let mut upgrades = vec![game::upgrades::Upgrade::default(); UPGRADES_MAX];
    let count = game::upgrades::load_upgrades(&database(root, "dbupgrade.dat")?, &mut upgrades)
        .map_err(|e| format!("dbupgrade: {e:?}"))?;
    upgrades.truncate(count as usize);
    let times = game::upgrades::load_times(world).map_err(|e| format!("dbworld: {e:?}"))?;
    assert!(upgrades.iter().all(|u| u.maximum <= 16), "small maxima");
    assert_eq!(times.len(), game::upgrades::STATS, "a pair per stat");
    Ok((upgrades, times.to_vec()))
}

/// The calamity classes by position, the earthquake's damage scaled by `factor`.
fn calamities(root: &Path, factor: f32) -> Result<Vec<game::calamity::Class>, String> {
    assert!(factor.is_finite() && factor > 0.0, "a damage factor");
    let mut classes = vec![game::calamity::Class::default(); game::calamity::CALAMITY_CLASSES_MAX];
    let effects = database(root, "dbgfxeffects.dat")?;
    let files = (&database(root, "dbcalamity.dat")?[..], &effects[..]);
    let loaded = game::calamity::load_classes(files, factor, &mut classes)
        .map_err(|e| format!("dbcalamity: {e:?}"))?;
    assert!(loaded as usize <= classes.len(), "a class per record at most");
    Ok(classes)
}

/// The stalks of a finished Farm's mesh (`game::farm_mesh`): the first farm effect's.
pub(crate) fn farm_stalks(root: &Path) -> Result<Option<game::farm_mesh::Stalks>, String> {
    let bytes = database(root, "dbgfxeffects.dat")?;
    let record = db::generated::dbgfxeffects::RECORD_BYTES;
    let table = db::Table::parse(&bytes, record).map_err(|e| format!("dbgfxeffects: {e:?}"))?;
    let found = (0..table.count()).find_map(|at| game::farm_mesh::Stalks::read(&table, at));
    assert!(found.is_none_or(|stalks| stalks.rows > 0), "lines of stalks");
    assert!(table.count() > 0, "effects the game loads");
    Ok(found)
}

/// Each graphic effect's type (`game::graphic_effects`).
fn graphic_effects(root: &Path) -> Result<Vec<i32>, String> {
    let max = game::graphic_effects::GRAPHIC_EFFECTS_MAX;
    let mut types = vec![game::graphic_effects::NONE; max];
    let table = database(root, "dbgfxeffects.dat")?;
    let count = game::graphic_effects::load_types(&table, &mut types)
        .map_err(|e| format!("dbgfxeffects: {e:?}"))?;
    types.truncate(count as usize);
    assert!(types.len() <= max, "a bounded table");
    assert!(types.iter().any(|t| *t != game::graphic_effects::NONE), "effects the game loads");
    Ok(types)
}

/// The civilization categories and files.
type CivilizationTables = (Vec<game::civilization::Category>, BTreeMap<String, Vec<u8>>);

/// The civilization categories, only those read (the manager's count bounds a power's
/// category), and the civilization files (`game/data/civilizations`) by lowercase name; no
/// folder, no files.
fn civilizations(root: &Path) -> Result<CivilizationTables, String> {
    let mut categories =
        vec![game::civilization::Category::default(); game::civilization::CATEGORIES_MAX];
    let table = database(root, "dbcivilization.dat")?;
    let count = game::civilization::load_categories(&table, &mut categories)
        .map_err(|e| format!("dbcivilization: {e:?}"))?;
    categories.truncate(usize::try_from(count).expect("at most CATEGORIES_MAX"));
    let folder = root.join("game/data/civilizations");
    let found = if folder.is_dir() { files::by_stem(&folder, "civ")? } else { BTreeMap::new() };
    assert!(found.keys().all(|k| !k.is_empty()), "named files");
    assert!(categories.iter().all(|c| c.values.iter().all(|v| v.is_finite())), "numbers");
    Ok((categories, found))
}

/// The computer players' attributes (`dbcpbehavior`, `FUN_004d070e`).
pub fn attributes(root: &Path) -> Result<Attributes, String> {
    let mut attributes = Box::new([Attribute::default(); ATTRIBUTE_COUNT]);
    let table = database(root, "dbcpbehavior.dat")?;
    let loaded = game::computer::load_attributes(&table, &mut attributes)
        .map_err(|e| format!("dbcpbehavior: {e:?}"))?;
    assert!(u32::try_from(attributes.len()).is_ok_and(|n| loaded <= n), "attributes by id");
    assert!(attributes.iter().any(|a| *a != Attribute::default()), "attributes were read");
    Ok(attributes)
}

/// The cliff sets (`dbcliffterrain`).
pub fn cliff_sets(root: &Path) -> Result<game::cliffs::CliffSets, String> {
    let table = database(root, "dbcliffterrain.dat")?;
    assert!(!table.is_empty(), "a table read");
    let sets =
        game::cliffs::CliffSets::parse(&table).map_err(|e| format!("dbcliffterrain: {e:?}"))?;
    assert!(sets.chosen(0).is_some(), "the game's table has a default set");
    Ok(sets)
}

/// The herd animals' records, in table order.
fn animals(table: &[u8]) -> Result<Vec<game::herds::Animal>, String> {
    let mut animals = [game::herds::Animal::default(); game::herds::ANIMALS_MAX];
    let count =
        game::herds::load_animals(table, &mut animals).map_err(|e| format!("dbanimals: {e:?}"))?;
    assert!(count <= animals.len(), "within the table");
    assert!(count <= table.len(), "records within the file");
    Ok(animals[..count].to_vec())
}

/// Each terrain's class by position in `dbterrain`'s bytes: 0 for a slot not in use.
pub fn terrain_classes(file: &[u8]) -> Result<Vec<u8>, String> {
    let mut classes = Vec::new();
    db::variable::frame("dbterrain.dat", file, &mut |piece| {
        if piece.kind == "terrain"
            && let Some(row) = db::generated::dbterrain_terrain::Row::new(piece.record)
        {
            let class = u8::try_from(row.tile_class()).unwrap_or(0);
            classes.push(if row.slot() == -1 { 0 } else { class });
        }
    })
    .map_err(|e| format!("dbterrain: {e:?}"))?;
    assert!(classes.len() <= 256, "terrains are indexed by a byte");
    assert!(!classes.is_empty(), "dbterrain holds terrains");
    Ok(classes)
}

/// The default terrain (`DAT_008d1fd0`): the slot (`+0x50`, its position) of the first
/// `dbterrain` record with a name and a slot, which the terrain loader keeps as it reads them
/// (`LoadTerrainRecord_004d54a0`) and `EEMap`'s constructor stores at `+0x181734` (0051134e).
/// Record 2, `RM Ambients - Marsh`, with the user's data.
pub fn default_terrain(file: &[u8]) -> Result<u8, String> {
    let mut found = None;
    db::variable::frame("dbterrain.dat", file, &mut |piece| {
        if piece.kind == "terrain"
            && found.is_none()
            && let Some(row) = db::generated::dbterrain_terrain::Row::new(piece.record)
            && !row.name().is_empty()
            && row.slot() != -1
        {
            found = Some(row.slot());
        }
    })
    .map_err(|e| format!("dbterrain: {e:?}"))?;
    let slot = found.ok_or("dbterrain: no terrain with a name and a slot")?;
    assert!(!file.is_empty(), "a table read");
    u8::try_from(slot).map_err(|_| format!("dbterrain: the default terrain is {slot}"))
}

/// Gives the default terrain to what the unpacked map chunk `map` paints with a terrain
/// `dbterrain` (`file`) lacks, as `EEMap::Restore` does (`scenario::map::mend_terrains`): one
/// past the table's end, or in a slot that is not in use (`EETerrainTable::Get` 004d5d21).
pub fn mend_terrains(file: &[u8], map: &mut [u8]) -> Result<u32, String> {
    let first = default_terrain(file)?;
    let mut known = Vec::new();
    db::variable::frame("dbterrain.dat", file, &mut |piece| {
        if piece.kind == "terrain"
            && let Some(row) = db::generated::dbterrain_terrain::Row::new(piece.record)
        {
            known.push(row.slot() >= 0);
        }
    })
    .map_err(|e| format!("dbterrain: {e:?}"))?;
    assert!(known.len() <= 256, "terrains are indexed by a byte");
    let holds = |terrain: u8| known.get(usize::from(terrain)).copied().unwrap_or(false);
    if !holds(first) {
        return Err(format!("dbterrain: the default terrain {first} is not in its own slot"));
    }
    scenario::map::mend_terrains(map, first, &holds).map_err(|e| format!("map: {e:?}"))
}

/// The civilization categories and each nation's powers, by position in
/// `game::computer::nations::NATIONS`, from which each computer player of a random-map game picks
/// one on its first think; `None` for a nation no civilization file has.
#[derive(Clone, Debug)]
pub struct NationFiles {
    categories: Vec<game::civilization::Category>,
    powers: Vec<game::civilization::Power>,
    spans: Vec<Option<(u16, u16)>>,
}

impl NationFiles {
    /// The nations among `tables`' civilization files.
    pub fn of(tables: &Tables) -> NationFiles {
        let (mut powers, mut spans) = (Vec::new(), Vec::new());
        for nation in &game::computer::nations::NATIONS {
            let found = powers_of(nation.name, &tables.civilizations);
            spans.push(found.map(|found| {
                let start = u16::try_from(powers.len()).expect("a few hundred powers");
                let count = u16::try_from(found.len()).expect("a bounded list");
                powers.extend(found);
                (start, count)
            }));
        }
        assert_eq!(spans.len(), game::computer::nations::NATION_COUNT, "one entry a nation");
        assert!(!tables.categories.is_empty(), "the categories the powers name");
        NationFiles { categories: tables.categories.clone(), powers, spans }
    }

    /// The files as the computer players borrow them.
    pub fn nations(&self) -> game::computer::nations::Nations<'_> {
        assert_eq!(self.spans.len(), game::computer::nations::NATION_COUNT, "one a nation");
        assert!(!self.categories.is_empty(), "categories loaded");
        game::computer::nations::Nations {
            categories: &self.categories,
            powers: &self.powers,
            spans: &self.spans,
        }
    }
}
