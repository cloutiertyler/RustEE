//! Events, effects and unit sets: what a researched tech does (`notes/economy.md` 5).
//!
//! A tech fires an event; an event is an ordered list of effects (`dbevents`); an effect
//! (`dbeffects`) changes per-player class stats, converts units, or does something outside the
//! simulation (graphics, sounds, buttons). Unit sets (`dbunitset`) name the classes an effect
//! reaches; their membership is resolved once, at load, into a bitset of classes per set.

use crate::classes::{CLASS_COUNT_MAX, Class};
use db::generated::{dbeffects_effect, dbevents_event, dbunitset};

/// Effects and events are fixed-size tables in the data.
pub const EFFECT_COUNT_MAX: usize = 2000;
pub const EVENT_COUNT_MAX: usize = 1500;
/// Effect positions across every event's list; the shipped data has 976.
pub const EVENT_EFFECTS_MAX: usize = 4096;
pub const UNIT_SET_COUNT_MAX: usize = 256;
/// One bit per class.
pub const SET_WORDS: usize = CLASS_COUNT_MAX / 64;

const _: () = assert!(CLASS_COUNT_MAX % 64 == 0);

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Effect {
    pub kind: i32,
    /// The class it targets (a `dbobjects` position), or -1 to use `unit_set`.
    pub object: i32,
    pub target_object: i32,
    pub unit_set: i32,
    pub attribute: i32,
    pub tech_id: i32,
    pub add: f32,
    pub multiply: f32,
    pub set: f32,
    /// For attribute 40, the `dbareaeffect` id that becomes the class's first area effect
    /// (`FUN_005ba24b`); -1 or 0 elsewhere.
    pub area_effect: i32,
    /// For kind 6, the `dbgraphics` position that becomes the object's graphic (`+0x24`); for
    /// kinds 15 to 21, the `dbsounds` position that becomes one of its sounds (`+0x30`); for
    /// kind 1, the `dbbuttons` position installed on the tech's node and class (`+0x34`).
    pub graphic: i32,
    pub sound: i32,
    pub button: i32,
}

/// An event's effects: `count` positions from `first` in the shared list.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Event {
    pub first: u16,
    pub count: u16,
}

/// Everything effects need, borrowed from caller storage.
#[derive(Clone, Copy, Debug)]
pub struct Catalog<'a> {
    pub effects: &'a [Effect],
    pub events: &'a [Event],
    /// Effect positions, the events' lists back to back.
    pub event_effects: &'a [u16],
    /// Per unit set, a bit per class that belongs to it.
    pub sets: &'a [[u64; SET_WORDS]],
    /// Per unit set, whether its record lists no family and no object (`FUN_0042e394`), which
    /// makes it hold every object ([`load_listless`]). Empty, no set counts as listless.
    pub listless: &'a [bool],
    /// Area effect templates (`dbareaeffect`), by id.
    pub areas: &'a [Area],
    /// Calamity classes (`dbcalamity`), by position.
    pub calamities: &'a [crate::calamity::Class],
    /// Unit upgrades (`dbupgrade`), by position, and each stat's times (`dbworld` 57 to 72).
    pub upgrades: &'a [crate::upgrades::Upgrade],
    pub upgrade_times: &'a [(u32, u32)],
    /// Every graphic's animations (`dbgraphics`, by position; `crate::animation::load_graphics`),
    /// which effect kind 6 installs with the graphic it names (`crate::media`). Empty, no kind
    /// 6 effect can find its graphic, and none applies.
    pub graphics: &'a [crate::animation::Animations],
    /// Each graphic effect's type (`dbgfxeffects`, by position; `crate::graphic_effects`),
    /// [`crate::graphic_effects::NONE`] where the game loads none. Empty, a scenario's graphic
    /// effect finds none and does nothing.
    pub graphic_effects: &'a [i32],
}

/// An area effect template (`EEAreaEffectTemplate`, `dbareaeffect`; `notes/combat.md` 4.5).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Area {
    /// 1 healing, 2 morale, 3 calamity immunity, 4 conversion immunity, 5 morale from
    /// buildings, 6 morale from military heroes, 7 an economy kind, 8 cloaking; 0 none.
    pub kind: i32,
    /// 1 a square, 2 a circle.
    pub shape: i32,
    /// 1 the source's player, 2 allied players, 3 enemy players, 4 everyone.
    pub players: i32,
    /// The unit set the covered units must belong to; negative for any.
    pub unit_set: i32,
    /// Its strength: the healing rate, or a morale effect's morale.
    pub amount: i32,
    pub radius: f32,
    /// Cloaking's reveal range (`dbareaeffect` 0x88, template `+0x3c`, which
    /// `EEAECloaking`'s slot 6 (006635e6) returns): 2 for "Cloaking Rng 2" (`crate::cloak`).
    pub range: i32,
}

impl Catalog<'_> {
    pub const fn empty() -> Catalog<'static> {
        Catalog {
            effects: &[],
            events: &[],
            event_effects: &[],
            sets: &[],
            listless: &[],
            areas: &[],
            calamities: &[],
            upgrades: &[],
            upgrade_times: &[],
            graphics: &[],
            graphic_effects: &[],
        }
    }

    /// The effects event `event` runs, in order.
    pub fn event(&self, event: i32) -> impl Iterator<Item = &Effect> {
        let found = usize::try_from(event).ok().and_then(|e| self.events.get(e)).copied();
        let Event { first, count } = found.unwrap_or_default();
        let positions =
            self.event_effects.get(usize::from(first)..usize::from(first) + usize::from(count));
        assert!(found.is_none() || positions.is_some(), "load keeps lists inside the buffer");
        positions.unwrap_or(&[]).iter().filter_map(|p| self.effects.get(usize::from(*p)))
    }

    /// Whether unit set `set`'s record lists no family and no object (`FUN_0042e394`): such a
    /// set holds every object, and a caller that asks first can pass over it, as the
    /// willingness measure does with GateCrushers (`notes/computer_players.md`).
    pub fn lists_nothing(&self, set: i32) -> bool {
        let found = usize::try_from(set).ok().and_then(|s| self.listless.get(s)).copied();
        assert!(self.listless.is_empty() || self.listless.len() == self.sets.len());
        found.unwrap_or(false)
    }

    /// Whether class `class` belongs to unit set `set`.
    pub fn in_set(&self, set: i32, class: u16) -> bool {
        let Some(bits) = usize::try_from(set).ok().and_then(|s| self.sets.get(s)) else {
            return false;
        };
        assert!(usize::from(class) < CLASS_COUNT_MAX);
        bits[usize::from(class) / 64] >> (class % 64) & 1 == 1
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CatalogError {
    Table(db::Error),
    TooMany,
}

/// Reads `dbeffects` into `effects`, by position.
pub fn load_effects(file: &[u8], effects: &mut [Effect]) -> Result<u32, CatalogError> {
    let mut count: usize = 0;
    let mut overflow = false;
    db::variable::frame("dbeffects.dat", file, &mut |piece| {
        let Some(row) = dbeffects_effect::Row::new(piece.record) else { return };
        let Some(slot) = effects.get_mut(count) else {
            overflow = true;
            return;
        };
        *slot = Effect {
            kind: row.kind(),
            object: row.object(),
            target_object: row.target_object(),
            unit_set: row.unit_set(),
            attribute: row.attribute(),
            tech_id: row.tech_id(),
            add: finite(row.add_value()),
            multiply: finite(row.multiply_value()),
            set: finite(row.set_value()),
            area_effect: row.area_effect(),
            graphic: row.graphic(),
            sound: row.sound(),
            button: row.button(),
        };
        count += 1;
    })
    .map_err(CatalogError::Table)?;
    if overflow {
        return Err(CatalogError::TooMany);
    }
    assert!(count <= effects.len());
    assert!(
        effects[..count]
            .iter()
            .all(|e| e.add.is_finite() && e.multiply.is_finite() && e.set.is_finite())
    );
    Ok(u32::try_from(count).expect("bounded"))
}

/// Reads `dbevents` into `events`, by position, with their effect lists in `event_effects`.
pub fn load_events(
    file: &[u8],
    events: &mut [Event],
    event_effects: &mut [u16],
) -> Result<u32, CatalogError> {
    let (mut count, mut used): (usize, usize) = (0, 0);
    let mut overflow = false;
    db::variable::frame("dbevents.dat", file, &mut |piece| {
        if piece.kind == "event" {
            let fits = dbevents_event::Row::new(piece.record).is_some() && count < events.len();
            overflow |= !fits;
            count += usize::from(fits);
            return;
        }
        // The list that follows the event just counted.
        let Some(event) = count.checked_sub(1).and_then(|e| events.get_mut(e)) else { return };
        let positions = piece
            .record
            .bytes
            .chunks_exact(4)
            .map(|w| u32::from_le_bytes([w[0], w[1], w[2], w[3]]));
        event.first = u16::try_from(used).unwrap_or(u16::MAX);
        for position in positions {
            let Some(slot) = event_effects.get_mut(used) else {
                overflow = true;
                return;
            };
            *slot = u16::try_from(position).unwrap_or(u16::MAX);
            used += 1;
        }
        event.count = u16::try_from(used - usize::from(event.first)).unwrap_or(0);
    })
    .map_err(CatalogError::Table)?;
    if overflow {
        return Err(CatalogError::TooMany);
    }
    assert!(used <= event_effects.len() && count <= events.len());
    assert!(events[..count].iter().all(|e| usize::from(e.first) + usize::from(e.count) <= used));
    Ok(u32::try_from(count).expect("bounded"))
}

/// Reads `dbareaeffect` into `areas`, each template at its id (`FUN_0066396a` keeps records
/// with an id of at least 1); returns how many.
pub fn load_areas(file: &[u8], areas: &mut [Area]) -> Result<u32, CatalogError> {
    use db::generated::dbareaeffect::{RECORD_BYTES, Row};
    let table = db::Table::parse(file, RECORD_BYTES).map_err(CatalogError::Table)?;
    let mut loaded = 0u32;
    areas.fill(Area::default());
    for position in 0..table.count() {
        let row = Row::new(table.record(position).expect("in range")).expect("whole records");
        let Some(slot) =
            usize::try_from(row.id()).ok().filter(|i| *i >= 1).and_then(|i| areas.get_mut(i))
        else {
            continue;
        };
        let radius = row.radius();
        *slot = Area {
            kind: row.effect_kind(),
            shape: row.area_shape(),
            players: row.affected_players(),
            unit_set: row.affected_unit_set(),
            amount: row.healing_rate(),
            range: row.building_morale_max(),
            radius: if radius.is_finite() && radius > 0.0 { radius } else { 0.0 },
        };
        loaded += 1;
    }
    assert!(loaded <= table.count(), "a template per record at most");
    assert!(areas.iter().all(|a| a.radius >= 0.0), "reaches are not negative");
    Ok(loaded)
}

/// Resolves `dbunitset` into a bitset of classes per set (`EEUnitSetManager::Load` 0052c0a3,
/// `FamilySetContains_0052bfa4`): with families listed, the classes of those families except the
/// listed objects; otherwise the listed objects; with neither, every class. A record whose id is
/// below 1 holds no set (the original keeps a null entry) and so no members. Then members of the
/// include set join and members of the exclude set leave, for links above 0 and inside the
/// table, as the loader stores them; those links can chain, so this repeats until nothing
/// changes (at most once per set).
pub fn load_sets(
    file: &[u8],
    classes: &[Class],
    sets: &mut [[u64; SET_WORDS]],
    scratch: &mut [[u64; SET_WORDS]],
) -> Result<u32, CatalogError> {
    let table = db::Table::parse(file, dbunitset::RECORD_BYTES).map_err(CatalogError::Table)?;
    let count = crate::map::index(table.count());
    if count > sets.len().min(scratch.len()).min(UNIT_SET_COUNT_MAX) {
        return Err(CatalogError::TooMany);
    }
    let mut links = [(-1i32, -1i32); UNIT_SET_COUNT_MAX];
    let base = scratch;
    for (position, (bits, link)) in base.iter_mut().zip(links.iter_mut()).take(count).enumerate() {
        let record = table.record(u32::try_from(position).expect("small")).expect("in range");
        let row = dbunitset::Row::new(record).expect("whole records");
        if row.id() < 1 {
            *bits = [0; SET_WORDS];
            *link = (-1, -1);
            continue;
        }
        *bits = members(&row, classes);
        *link = (row.include_unit_set(), row.exclude_unit_set());
    }
    sets[..count].copy_from_slice(&base[..count]);
    for _ in 0..count {
        let mut changed = false;
        for set in 0..count {
            let mut bits = base[set];
            let (include, exclude) = links[set];
            // The loader stores a link only when it is above 0 and below the set count.
            if let Some(included) = usize::try_from(include).ok().filter(|i| *i > 0 && *i < count) {
                bits.iter_mut().zip(&sets[included]).for_each(|(b, i)| *b |= i);
            }
            if let Some(excluded) = usize::try_from(exclude).ok().filter(|e| *e > 0 && *e < count) {
                bits.iter_mut().zip(&sets[excluded]).for_each(|(b, e)| *b &= !e);
            }
            changed |= bits != sets[set];
            sets[set] = bits;
        }
        if !changed {
            break;
        }
    }
    assert!(count <= UNIT_SET_COUNT_MAX);
    Ok(u32::try_from(count).expect("bounded"))
}

/// The highest family a unit set keeps (`EEUnitSet::AddFamily_0052beed` refuses 0x39 and up).
const FAMILY_MAX: i32 = 0x38;

/// Per unit set, by position, whether its record lists no family and no object: the sets
/// that hold every object (`FUN_0042e394` tests both of the set's lists for none). A record
/// whose id is below 1 has no set (the original keeps a null entry) and is not listless. Returns
/// the number of sets.
pub fn load_listless(file: &[u8], listless: &mut [bool]) -> Result<u32, CatalogError> {
    let table = db::Table::parse(file, dbunitset::RECORD_BYTES).map_err(CatalogError::Table)?;
    let count = crate::map::index(table.count());
    if count > listless.len().min(UNIT_SET_COUNT_MAX) {
        return Err(CatalogError::TooMany);
    }
    for (position, flag) in listless.iter_mut().take(count).enumerate() {
        let record = table.record(u32::try_from(position).expect("small")).expect("in range");
        let row = dbunitset::Row::new(record).expect("whole records");
        let (families, objects) = lists(&row);
        *flag = row.id() >= 1 && families.iter().chain(&objects).all(|kept| *kept < 0);
    }
    assert!(count <= UNIT_SET_COUNT_MAX);
    assert!(listless.len() >= count, "a flag per set");
    Ok(u32::try_from(count).expect("bounded"))
}

/// A record's family and object lists as the loader keeps them, -1 where an entry is dropped:
/// `EEUnitSet::AddFamily_0052beed` keeps only families 1 to 56 (and marks the set as
/// family-based when it keeps one); the loader passes only positive object ids on.
fn lists(row: &dbunitset::Row<'_>) -> ([i32; 8], [i32; 8]) {
    let families = [
        row.family_0(),
        row.family_1(),
        row.family_2(),
        row.family_3(),
        row.family_4(),
        row.family_5(),
        row.family_6(),
        row.family_7(),
    ];
    let objects = [
        row.object_0(),
        row.object_1(),
        row.object_2(),
        row.object_3(),
        row.object_4(),
        row.object_5(),
        row.object_6(),
        row.object_7(),
    ];
    let families: [i32; 8] = families.map(|f| if (1..=FAMILY_MAX).contains(&f) { f } else { -1 });
    let objects: [i32; 8] = objects.map(|o| if o > 0 { o } else { -1 });
    assert!(families.iter().all(|f| *f == -1 || (1..=FAMILY_MAX).contains(f)), "kept families");
    assert!(objects.iter().all(|o| *o != 0), "no object 0");
    (families, objects)
}

/// A set's own members, before its include and exclude links.
fn members(row: &dbunitset::Row<'_>, classes: &[Class]) -> [u64; SET_WORDS] {
    let (families, objects) = lists(row);
    let by_family = families.iter().any(|f| *f > 0);
    // A set with neither list matches every object id, before its exclude set is applied.
    let everything = !by_family && objects.iter().all(|o| *o < 0);
    let mut bits = [0u64; SET_WORDS];
    for (class, kind) in classes.iter().enumerate().take(CLASS_COUNT_MAX) {
        let id = i32::try_from(class).expect("small");
        let listed = objects.contains(&id);
        let member = if everything {
            true
        } else if by_family {
            kind.present && families.contains(&kind.family) && !listed
        } else {
            kind.present && listed
        };
        if member {
            bits[class / 64] |= 1 << (class % 64);
        }
    }
    assert!(bits.iter().map(|w| w.count_ones()).sum::<u32>() as usize <= classes.len());
    bits
}

/// Effects' amounts as the simulation can hold them: anything not finite counts as unset.
fn finite(value: f32) -> f32 {
    let kept = if value.is_finite() { value } else { 0.0 };
    assert!(kept.is_finite());
    kept
}

#[cfg(test)]
mod tests {
    //! Unit sets resolve as `EEUnitSetManager::Load` (0052c0a3) and `FamilySetContains_0052bfa4`
    //! do: a table is built in memory, record by record at the loader's offsets, and each set's
    //! members are compared with what the original's membership test answers.
    extern crate std;
    use super::*;
    use std::vec;
    use std::vec::Vec;

    /// One `dbunitset` record: id, families, objects, include and exclude links.
    fn record(id: i32, families: &[i32], objects: &[i32], links: (i32, i32)) -> Vec<u8> {
        let mut bytes = vec![0u8; dbunitset::RECORD_BYTES as usize];
        let mut put = |offset: usize, value: i32| {
            bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
        };
        put(0x68, id);
        for slot in 0..8 {
            put(0x6c + 4 * slot, families.get(slot).copied().unwrap_or(-1));
            put(0x8c + 4 * slot, objects.get(slot).copied().unwrap_or(-1));
        }
        put(0xac, links.0);
        put(0xb0, links.1);
        bytes
    }

    fn resolve(records: &[Vec<u8>], classes: &[Class]) -> Vec<[u64; SET_WORDS]> {
        let mut file = u32::try_from(records.len()).unwrap().to_le_bytes().to_vec();
        records.iter().for_each(|r| file.extend_from_slice(r));
        let mut sets = vec![[0u64; SET_WORDS]; UNIT_SET_COUNT_MAX];
        let mut scratch = vec![[0u64; SET_WORDS]; UNIT_SET_COUNT_MAX];
        let count = load_sets(&file, classes, &mut sets, &mut scratch).unwrap();
        sets.truncate(count as usize);
        sets
    }

    fn holds(set: &[u64; SET_WORDS], class: usize) -> bool {
        set[class / 64] >> (class % 64) & 1 == 1
    }

    #[test]
    fn sets_resolve_as_the_original_tests_membership() {
        let mut classes = vec![Class::default(); 8];
        for (class, family) in [(1, 5), (2, 5), (3, 7), (4, 60)] {
            classes[class].present = true;
            classes[class].family = family;
        }
        let sets = resolve(
            &[
                record(0, &[], &[], (-1, -1)),   // a null entry: no set at all
                record(1, &[], &[], (-1, 2)),    // neither list: every class, less set 2
                record(2, &[5], &[2], (-1, -1)), // family 5 without object 2
                record(3, &[60], &[3], (0, -1)), // family 60 is refused: objects; link 0 too
                record(-1, &[7], &[], (-1, -1)), // unused record: no members
                record(5, &[], &[3], (2, 4)),    // object 3, joined by set 2
            ],
            &classes,
        );
        assert!((0..8).all(|c| !holds(&sets[0], c)), "a null entry holds nothing");
        assert!(holds(&sets[1], 0) && holds(&sets[1], 2) && holds(&sets[1], 7));
        assert!(!holds(&sets[1], 1), "the exclude set takes its members out");
        assert!(holds(&sets[2], 1) && !holds(&sets[2], 2) && !holds(&sets[2], 3));
        assert!(holds(&sets[3], 3) && !holds(&sets[3], 4), "a family above 56 is not kept");
        assert!(!holds(&sets[3], 0), "an include link of 0 is not stored");
        assert!((0..8).all(|c| !holds(&sets[4], c)), "an id below 1 holds nothing");
        assert!(holds(&sets[5], 3) && holds(&sets[5], 1) && !holds(&sets[5], 2));
    }

    /// A set whose record lists no family and no object is listless (`FUN_0042e394`), whatever
    /// its links, as `dbunitset` 97 GateCrushers is (no lists, include 96); a family the loader
    /// refuses counts as no entry, and a null entry (id below 1) is not listless.
    #[test]
    fn listless_sets_are_the_records_with_no_kept_list() {
        let records = [
            record(0, &[], &[], (-1, -1)),
            record(1, &[], &[], (2, -1)),
            record(2, &[5], &[], (-1, -1)),
            record(3, &[60], &[], (-1, -1)),
            record(4, &[], &[3], (-1, -1)),
        ];
        let mut file = u32::try_from(records.len()).unwrap().to_le_bytes().to_vec();
        records.iter().for_each(|r| file.extend_from_slice(r));
        let mut listless = [true; 8];
        let count = load_listless(&file, &mut listless).unwrap();
        assert_eq!(count, 5);
        assert_eq!(listless[..5], [false, true, false, true, false]);
        let sets = resolve(&records, &[Class::default(); 8]);
        let catalog = Catalog { sets: &sets, listless: &listless[..5], ..Catalog::empty() };
        assert!(catalog.lists_nothing(1) && !catalog.lists_nothing(2));
        assert!(!catalog.lists_nothing(5) && !catalog.lists_nothing(-1), "no such set");
    }
}
