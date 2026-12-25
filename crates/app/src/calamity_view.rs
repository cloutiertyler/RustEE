//! What a calamity shows and sounds as it starts and as it infects (`notes/calamities.md` 10),
//! derived each frame from the running world's calamities, as `effects.rs` derives deaths and
//! landings. The world is only read: none of this reaches the simulation or its checksum.
//!
//! - **The start.** A calamity whose `Begin` succeeded is in the world's list from that tick on
//!   (`EECalamityManager_cpp_004a9130`), so one the last frame did not see has just begun. Its
//!   record's sound (`dbcalamity` 0xd4, a `dbsounds` position: the class's `+0x34`, which
//!   `EECCAreaEffect::Begin` 004a98ed plays) sounds at its point. An area effect (kind 16)
//!   places its first graphic (0x94, the class's `+0x28`) there too, at the ground's height, 0
//!   over water (tile classes 1 and 10), through `FUN_004fb6d4` **[sure]**; the cries' and the
//!   hurricane's `Begin` show theirs the same way when a unit cast them, and the volcano's its
//!   rising graphic below and left of the point ([`start_graphic`]) **[sure]**. The hurricane's
//!   point is its tile's lowest corner lifted by the height its `Begin` recorded (`+0x64`,
//!   `game::calamity_begin`). Fire's `Begin` (004aaa25) shows its first graphic on its unit, and
//!   the plague's spread effect (`EECCPlague::CreateSpreadEffect` 004ac025) sends its first
//!   graphic from the caster to its unit as a beam when it is one (type 64,
//!   `CreateEffectBetweenUnits_004fb4df`), and hands a type 35 to the ground markings' factory
//!   (`CreateGroundMarkingEffect_004fbc68`), which makes nothing of that type ([`target_graphic`]). The original
//!   starts the hurricane's sound only as its storm rises (`EECCHurricane::Update` 004ab020,
//!   `StartSound` 004aaf7c), with the storm's own graphic (the second, `SpawnStormUnit_004aad83`
//!   through `CreateEffect_004fae07`): the frame that sees the storm first ([`Event::Rose`]).
//!   Calamities are told apart by their serial (`game::calamity::Calamity::serial`), so a
//!   storm's moving point keeps its [`Key`]. The earthquake's strip sent from the caster is
//!   `crate::quake_view`'s.
//! - **Infection.** An area effect's functor shows its graphic (0x98, the class's `+0x2c`,
//!   which `EECCAreaEffect::InitializeFromData` 004a9bb2 hands to the functor) on each unit it
//!   infects, at the unit's ground height (`EEAreaEffectFunctor::Infect` 004a7486) **[sure]**.
//!   Fire's functor shows its second graphic (the class's `+0x2c`, which
//!   `EECCFire::InitializeFromData` 004aab0e hands it as `+0x4`) on each unit it catches
//!   (`EEFireFunctor::Infect` 004af994) **[sure]**. The plague's functor shows
//!   the infected unit's own class effect instead (class `+0x3cc`, 004afc69): `crate::unit_effects`
//!   makes it **[sure]**.
//!
//! - **The loops.** The earthquake's, the hurricane's and the volcano's `StartSound` (004aa201,
//!   004aaf7c, 004add37) start the class's sound at volume 0, pitch 1, looping when its
//!   `dbsounds` record says so, and keep it (`SetSound` 004a8543) for the calamity's life; its
//!   volume and pan follow the calamity's position (`UpdateSoundParameters` 004a8874). The
//!   earthquake's volume is its strength, held to 0..1 (`EECCEarthquake::UpdateQuakeSound`
//!   004aa4e7): `+0x50` (record 0x68, 0.2 in the user's data) before its cracks and `+0x54`
//!   (0x70, 0.3) after (the instance's `+0x8c`, which `Update` 004aa638 sets as it lays them;
//!   `EECCEarthquake::InitializeFromData` 004aa312, read from the disassembly) **[sure]**.
//!   Loops stop with their calamity **[likely]**.
//!
//! Each consumer (the effects, the sounds) keeps its own [`Watch`], so neither depends on the
//! other's frame.

use game::calamity::{
    KIND_AREA_EFFECT, KIND_EXTRA_DAMAGE, KIND_FIRE, KIND_HURRICANE, KIND_VOLCANO,
};

/// The tile classes over which a calamity's graphic stands at height 0 (`004a98ed`, `004a7486`:
/// the terrain height elsewhere).
const WATER_CLASSES: [u8; 2] = [1, 10];
/// The most calamities a frame compares against the last: the world's own bound.
const WATCHED_MAX: usize = game::calamity::CALAMITIES_MAX;

/// A `dbcalamity` record's presentation: its kind, its first and second graphics (`dbgfxeffects`
/// positions) and its sound (a `dbsounds` position).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Record {
    pub kind: i32,
    /// The earthquake's sound volumes before and after its cracks (record 0x68 and 0x70).
    pub strengths: (f32, f32),
    /// The earthquake's camera shake (`crate::quake_view`).
    pub shake: Shake,
    /// The famine's reach in tiles (0xb4, the class's `+0x3c`), at most 16.
    pub reach: u32,
    pub first: Option<u16>,
    pub second: Option<u16>,
    /// The third graphic (0x9c, the class's `+0x30`): the hurricane's lightning, which
    /// `EECCHurricane::Update` (004ab020) makes on each unit a pulse blows on when its type is 8
    /// (`effects.rs` `hurricane_lightning`).
    pub third: Option<u16>,
    /// The fourth graphic (0xa0): Time Warp's `+0x34`, which it makes at half its unit's height
    /// as it lifts it (`Update` 004ad00d) and as it puts it back (004acc75).
    pub fourth: Option<u16>,
    /// Record 0xcd, which a cry's functor keeps at `+0x20`
    /// (`EECCAEExtraDamage::InitializeFromData`): whether each unit it reaches shows its class's
    /// effect 24, the Ion Pulse Cannon's wave, rather than effect 25, a battle cry's (004a73b3).
    pub pulses: bool,
    pub sound: Option<u16>,
    /// The second sound (0xd8): Time Warp's `+0x3c`, which its `PlayEffect` (004acb8a) plays as
    /// its unit leaves and comes back (`EECCTimeWarp::InitializeFromData` 004aca28, read from
    /// the disassembly, keeps 0xd4 at `+0x38` and 0xd8 at `+0x3c`).
    pub second_sound: Option<u16>,
}

/// An earthquake's camera shake (`EECCEarthquake::InitializeFromData` 004aa312): its strengths
/// before and after the cracks (record 0x68, 0x70: `+0x50`, `+0x54`), the least of each (0x64,
/// 0x6c: `+0x58`, `+0x5c`), the falloff with the camera's distance (`1 / 0xb4`, `+0x68`) and
/// its size (0xbc, `+0x3c`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Shake {
    pub strengths: (f32, f32),
    pub least: (f32, f32),
    pub falloff: f32,
    pub size: f32,
}

/// Every `dbcalamity` record's presentation, by position.
#[derive(Clone, Debug, Default)]
pub struct Records {
    records: Vec<Record>,
}

/// `1 / n` in `f32`, none for 0 (the shake's falloff from its record's 0xb4).
fn per(n: i32) -> f32 {
    let n = f32::from(i16::try_from(n).unwrap_or(i16::MAX));
    let per = if n == 0.0 { 0.0 } else { 1.0 / n };
    assert!(per.is_finite(), "a share");
    per
}

/// A reference to a record: none at 0 (each table's "None" record) or below.
fn reference(value: i32) -> Option<u16> {
    let found = u16::try_from(value).ok().filter(|v| *v > 0);
    assert!(found.is_none() || value > 0, "only positive positions");
    found
}

impl Records {
    /// Reads `dbcalamity` from the user's files under `root`; missing, none.
    pub fn load(root: &std::path::Path) -> Records {
        use db::generated::dbcalamity::{RECORD_BYTES, Row};
        let bytes = std::fs::read(root.join("game/data/db/dbcalamity.dat")).unwrap_or_default();
        let Ok(table) = db::Table::parse(&bytes, RECORD_BYTES) else { return Records::default() };
        let records: Vec<Record> = (0..table.count())
            .map(|n| {
                table.record(n).and_then(Row::new).map_or(Record::default(), |row| Record {
                    kind: row.kind(),
                    strengths: (row.factor_2(), row.factor_4()),
                    reach: u32::try_from(row.amount_1().clamp(0, 16)).unwrap_or(0),
                    shake: Shake {
                        strengths: (row.factor_2(), row.factor_4()),
                        least: (row.factor_1(), row.factor_3()),
                        falloff: per(row.amount_1()),
                        size: f32::from(i16::try_from(row.amount_3()).unwrap_or(0)),
                    },
                    first: reference(row.first_graphic_effect()),
                    second: reference(row.second_graphic_effect()),
                    third: reference(row.third_graphic_effect()),
                    fourth: reference(row.unread_0xa0()),
                    pulses: row.water_only(),
                    sound: u16::try_from(row.sound()).ok(),
                    second_sound: u16::try_from(row.second_sound()).ok(),
                })
            })
            .collect();
        assert!(records.len() <= WATCHED_MAX.max(1 << 12), "a bounded table");
        assert!(records.iter().all(|r| r.first != Some(0)), "0 is no graphic");
        Records { records }
    }

    /// Record `class`'s presentation, if the table has it.
    pub fn get(&self, class: u8) -> Option<&Record> {
        let found = self.records.get(usize::from(class));
        assert!(found.is_none_or(|r| r.second != Some(0)), "0 is no graphic");
        found
    }
}

/// What a frame saw happen: calamity `serial` of record `class` cast by `caster` began at `at`
/// on unit `target` (`u32::MAX` for none) with `Begin`'s `height`; its storm rose at `at`; or
/// it infected unit `unit`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Event {
    Started {
        class: u8,
        serial: Key,
        caster: u32,
        at: (f32, f32),
        target: u32,
        height: f32,
    },
    Rose {
        class: u8,
        serial: Key,
        at: (f32, f32),
    },
    /// Its stage moved on: its first stage passed (`cracked`) at `at`, or, when `back`, its unit
    /// `unit` came back (`returned`); Time Warp's `PlayEffect` (004acb8a) shows and sounds these.
    Staged {
        class: u8,
        serial: Key,
        at: (f32, f32),
        unit: u32,
        back: bool,
    },
    Infected {
        class: u8,
        caster: u32,
        unit: u32,
    },
    /// It left the list: its `End` ran (`EECalamityManager` removes a calamity whose `Update`
    /// says it is over and calls the class's slot 2 on it).
    Ended {
        class: u8,
        serial: Key,
    },
}

/// A calamity as a frame tells it apart: its serial, which no other calamity of the game
/// shares.
pub type Key = u32;

/// Calamity `calamity`'s [`Key`].
pub fn key(calamity: &game::calamity::Calamity) -> Key {
    calamity.serial
}

/// The stages a frame saw a calamity in: its storm risen, its first stage passed, its unit
/// back.
const RISEN: u8 = 1;
const CRACKED: u8 = 2;
const RETURNED: u8 = 4;

/// `calamity`'s stages, as [`RISEN`], [`CRACKED`] and [`RETURNED`].
fn stages(calamity: &game::calamity::Calamity) -> u8 {
    let risen = if calamity.storm == u32::MAX { 0 } else { RISEN };
    let stages = risen
        | if calamity.cracked { CRACKED } else { 0 }
        | if calamity.returned { RETURNED } else { 0 };
    assert!(stages <= RISEN | CRACKED | RETURNED, "three stages");
    stages
}

/// The calamities the last frame saw, each with the number of units it had infected and the
/// stages it was in.
#[derive(Clone, Debug, Default)]
pub struct Watch {
    seen: Vec<(Key, u16, u8)>,
    /// Each of those calamities' record, to tell what ended.
    classes: Vec<(Key, u8)>,
    /// Whether a frame has been seen: the calamities in play when watching starts (a loaded
    /// game's) began before it, and show nothing.
    started: bool,
}

impl Watch {
    /// The events since the last frame, whose calamities in play are `calamities` (the
    /// world's, `World::calamities`), into `events` (cleared first).
    pub fn step(&mut self, calamities: &[game::calamity::Calamity], events: &mut Vec<Event>) {
        events.clear();
        assert!(calamities.len() <= WATCHED_MAX, "the world's bound");
        for calamity in calamities {
            let here = key(calamity);
            let found = self.seen.iter().find(|(k, ..)| *k == here);
            let before = found.map(|(_, n, _)| *n);
            let (class, at) = (calamity.class, (calamity.x, calamity.y));
            let target = calamity.infected[..usize::from(calamity.infected_count)]
                .first()
                .copied()
                .unwrap_or(u32::MAX);
            if self.started && before.is_none() {
                let (caster, height) = (calamity.caster, calamity.height);
                events.push(Event::Started { class, serial: here, caster, at, target, height });
            }
            let now = stages(calamity);
            let earlier = found.map_or(if self.started { 0 } else { now }, |(.., s)| *s);
            let new = now & !earlier;
            if new & RISEN != 0 {
                events.push(Event::Rose { class, serial: here, at });
            }
            for back in [false, true] {
                if new & if back { RETURNED } else { CRACKED } != 0 {
                    events.push(Event::Staged { class, serial: here, at, unit: target, back });
                }
            }
            let from = before.unwrap_or(if self.started { 0 } else { calamity.infected_count });
            let infected = &calamity.infected[..usize::from(calamity.infected_count)];
            for &unit in infected.iter().skip(usize::from(from)) {
                let caster = calamity.caster;
                events.push(Event::Infected { class: calamity.class, caster, unit });
            }
        }
        for &(gone, ..) in &self.seen {
            if let Some(class) = self.classes.iter().find(|(k, _)| *k == gone).map(|(_, c)| *c)
                && !calamities.iter().any(|c| key(c) == gone)
            {
                events.push(Event::Ended { class, serial: gone });
            }
        }
        self.seen.clear();
        self.seen.extend(calamities.iter().map(|c| (key(c), c.infected_count, stages(c))));
        self.classes.clear();
        self.classes.extend(calamities.iter().map(|c| (key(c), c.class)));
        self.started = true;
        assert_eq!(self.seen.len(), calamities.len(), "every calamity seen");
    }
}

/// The height a calamity's graphic stands at over `(x, y)`: the ground's, or 0 over water.
pub fn graphic_height(map: &rts_engine::map::Map<'_>, (x, y): (f32, f32)) -> Option<f32> {
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "tested")]
    let tile = (x >= 0.0 && y >= 0.0).then(|| map.tile(x as u32, y as u32)).flatten()?;
    let height = if WATER_CLASSES.contains(&tile.class) { 0.0 } else { map.height_at(x, y)? };
    assert!(height.is_finite(), "a height");
    assert!(x.is_finite() && y.is_finite(), "a point");
    Some(height)
}

/// The height a calamity's start graphic stands at over `at`: a hurricane's at its tile's
/// lowest corner (the cast point's `z`, `StartCalamityAtTile_004a8e46` taking the tile's
/// `+0x10`) plus `height`, `Begin`'s `+0x64` (`EECCHurricane::Begin` 004aad1c); any other's at
/// [`graphic_height`].
pub fn start_height(
    map: &rts_engine::map::Map<'_>,
    record: &Record,
    at: (f32, f32),
    height: f32,
) -> Option<f32> {
    if record.kind != KIND_HURRICANE {
        return graphic_height(map, at);
    }
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "tested")]
    let tile = (at.0 >= 0.0 && at.1 >= 0.0).then_some((at.0 as u32, at.1 as u32));
    let (x, y) = tile.filter(|(x, y)| *x < map.side() && *y < map.side())?;
    let lifted = map.lowest(x, y) + height;
    assert!(lifted.is_finite(), "a height");
    assert!(record.kind == KIND_HURRICANE, "the hurricane's");
    Some(lifted)
}

/// The graphic a calamity's start shows on its unit: fire's first (`EECCFire::Begin` 004aaa25,
/// `CreateEffect_004fae07` on its target), with or without a caster.
///
/// The plague's spread effect (`EECCPlague::CreateSpreadEffect` 004ac025) is not one of these:
/// only with a caster (the instance's `+0x48`), its first graphic of type 64 is a beam between
/// the caster and its unit (`CreateEffectBetweenUnits_004fb4df`, the Mech Virus's, made by
/// `crate::model_effects::shots`), and of type 35 (the Plague's) is handed from the caster's
/// position to the unit's to `CreateGroundMarkingEffect_004fbc68`, which builds only types 26,
/// 37 and 45 and so makes nothing; any other type is not made.
pub fn target_graphic(record: &Record, caster: u32) -> Option<u16> {
    let graphic = record.first.filter(|_| record.kind == KIND_FIRE);
    assert!(graphic.is_none() || record.kind == KIND_FIRE, "fire's alone");
    assert!(caster == u32::MAX || caster >> 24 < 32, "a unit id or none");
    graphic
}

/// The graphic Time Warp's `PlayEffect` (004acb8a) shows as its unit leaves (the class's `+0x2c`,
/// its second, "out") or comes back (`back`: `+0x30`, its third, "in"), through
/// `CreateEffectAtPoint_004fb842`.
pub fn warp_graphic(record: &Record, back: bool) -> Option<u16> {
    let warp = record.kind == game::calamity::KIND_TIME_WARP;
    let graphic = if back { record.third } else { record.second }.filter(|_| warp);
    assert!(graphic.is_none() || warp, "Time Warp's alone");
    graphic
}

/// The graphic a hurricane's storm shows as it rises: the class's second
/// (`SpawnStormUnit_004aad83` makes it on the storm through `CreateEffect_004fae07`).
pub fn storm_graphic(record: &Record) -> Option<u16> {
    let graphic = record.second.filter(|_| record.kind == KIND_HURRICANE);
    assert!(graphic.is_none() || record.kind == KIND_HURRICANE, "the hurricane's");
    graphic
}

/// The graphic a start shows, by its record's kind, and where: the first graphic at the point
/// for an area effect (`EECCAreaEffect::Begin` 004a98ed), the Ion Pulse Cannon or a battle cry
/// (`EECCAEExtraDamage::Begin` 004a950a) and a hurricane (`EECCHurricane::Begin` 004aad1c), each
/// only with a caster (the instance's `+0x48`, the unit `FUN_004fb6d4` sends it from); and a
/// volcano's (`EECCVolcano::Begin` 004ad79f, through `CreateEffectAtPoint_004fb842`) half a tile
/// left of the point and a tile and a half below it (`DAT_00824ad0` 0.5, `DAT_00827584` 1.5,
/// read from the user's `Empire Earth.exe`), with or without one.
pub fn start_graphic(record: &Record, caster: u32, at: (f32, f32)) -> Option<(u16, (f32, f32))> {
    let cast = caster != u32::MAX;
    let shows = match record.kind {
        KIND_AREA_EFFECT | KIND_EXTRA_DAMAGE | KIND_HURRICANE => cast,
        kind => kind == KIND_VOLCANO,
    };
    let point = if record.kind == KIND_VOLCANO { (at.0 - 0.5, at.1 - 1.5) } else { at };
    let graphic = record.first.filter(|_| shows).map(|g| (g, point));
    assert!(graphic.is_none() || shows, "only the kinds that show one");
    assert!(point.0.is_finite() && point.1.is_finite(), "a point");
    graphic
}

/// The earthquake's looping sound's volume, as a share of full: its record's strength before
/// or after the cracks, held to 0..1 (`004aa4e7`); `None` for any other kind.
pub fn quake_volume(record: &Record, cracked: bool) -> Option<f32> {
    if record.kind != game::calamity::KIND_EARTHQUAKE {
        return None;
    }
    let strength = if cracked { record.strengths.1 } else { record.strengths.0 };
    let volume = if strength.is_nan() { 0.0 } else { strength.clamp(0.0, 1.0) };
    assert!((0.0..=1.0).contains(&volume), "held to 0..1");
    assert!(record.kind == game::calamity::KIND_EARTHQUAKE, "the earthquake's");
    Some(volume)
}

/// The graphic an infection shows: an area effect's or fire's second graphic.
pub fn infection_graphic(record: &Record) -> Option<u16> {
    let shows = record.kind == KIND_AREA_EFFECT || record.kind == KIND_FIRE;
    let graphic = record.second.filter(|_| shows);
    assert!(graphic.is_none() || shows, "area effects and fire only");
    graphic
}

#[cfg(test)]
mod tests {
    use super::{Event, Record, Watch};

    /// The watch sees nothing in the first frame (the calamities then began before it), a
    /// calamity cast after it once, as it starts, its storm once, as it rises, however far it
    /// then moves, and each unit infected once.
    #[test]
    #[allow(clippy::large_stack_arrays, reason = "two calamities at a time")]
    fn a_calamity_starts_once_and_infects_each_unit_once() {
        let old =
            game::calamity::Calamity { class: 1, caster: 3, x: 9.5, y: 2.5, ..Default::default() };
        let mut watch = Watch::default();
        let mut events = Vec::new();
        watch.step(&[old], &mut events);
        assert!(events.is_empty(), "in play before the watch");
        let mut new = game::calamity::Calamity {
            class: 2,
            serial: 1,
            caster: 7,
            x: 4.5,
            y: 5.5,
            height: 8.0,
            ..Default::default()
        };
        watch.step(&[old, new], &mut events);
        let started = Event::Started {
            class: 2,
            serial: 1,
            caster: 7,
            at: (4.5, 5.5),
            target: u32::MAX,
            height: 8.0,
        };
        assert_eq!(events, [started]);
        (new.storm, new.x) = (90, 5.5);
        watch.step(&[old, new], &mut events);
        assert_eq!(events, [Event::Rose { class: 2, serial: 1, at: (5.5, 5.5) }], "the storm");
        new.y = 7.5;
        watch.step(&[old, new], &mut events);
        assert!(events.is_empty(), "moved, but the same calamity");
        (new.infected[0], new.infected[1], new.infected_count) = (40, 41, 2);
        watch.step(&[old, new], &mut events);
        let infected = [
            Event::Infected { class: 2, caster: 7, unit: 40 },
            Event::Infected { class: 2, caster: 7, unit: 41 },
        ];
        assert_eq!(events, infected, "each infected once");
        watch.step(&[new], &mut events);
        let ended = [Event::Ended { class: 1, serial: 0 }];
        assert_eq!(events, ended, "started once, infected once; the old one's end told once");
        watch.step(&[new], &mut events);
        assert!(events.is_empty(), "nothing new");
    }

    /// Only an area effect shows an infection, and a start graphic shows for the area effect,
    /// the cries and the hurricane when cast by a unit, and for the volcano below and left of
    /// its point; the earthquake's loop is its strengths held to 0..1.
    #[test]
    fn the_kinds_that_show_graphics() {
        let area = Record {
            reach: 0,
            kind: 16,
            strengths: (0.0, 0.0),
            shake: super::Shake::default(),
            first: Some(3),
            second: Some(4),
            third: None,
            fourth: None,
            pulses: false,
            sound: Some(9),
            second_sound: Some(10),
        };
        let at = (4.5, 6.5);
        assert_eq!(super::start_graphic(&area, 7, at), Some((3, at)));
        assert_eq!(super::start_graphic(&area, u32::MAX, at), None, "a caster's alone");
        assert_eq!(super::infection_graphic(&area), Some(4));
        let quake = Record { kind: 3, ..area };
        assert_eq!(super::start_graphic(&quake, 7, at), None);
        assert_eq!(super::infection_graphic(&quake), None);
        assert_eq!(super::start_graphic(&Record { kind: 4, ..area }, 7, at), Some((3, at)));
        let cry = Record { kind: 17, ..area };
        assert_eq!(super::start_graphic(&cry, 7, at), Some((3, at)));
        let volcano = Record { kind: 9, ..area };
        let below = Some((3, (4.0, 5.0)));
        assert_eq!(super::start_graphic(&volcano, u32::MAX, at), below, "offset, uncast");
        let quake = Record { strengths: (0.2, 1.5), ..quake };
        assert_eq!(super::quake_volume(&quake, false), Some(0.2), "before the cracks");
        assert_eq!(super::quake_volume(&quake, true), Some(1.0), "held to full");
        assert_eq!(super::quake_volume(&area, false), None, "the earthquake's alone");
        let fire = Record { kind: 10, ..area };
        assert_eq!(super::target_graphic(&fire, u32::MAX), Some(3), "fire's on its unit, uncast");
        assert_eq!(super::infection_graphic(&fire), Some(4), "and on each it catches");
        let plague = Record { kind: 7, ..area };
        assert_eq!(super::target_graphic(&plague, u32::MAX), None, "uncast, none");
        assert_eq!(super::target_graphic(&plague, 7), None, "a beam between units, or nothing");
        assert_eq!(super::target_graphic(&area, 7), None, "not an area effect's");
        assert_eq!(super::storm_graphic(&Record { kind: 4, ..area }), Some(4), "the storm's");
        assert_eq!(super::storm_graphic(&volcano), None, "the hurricane's alone");
        let warp = Record { kind: 14, third: Some(5), ..area };
        assert_eq!(super::warp_graphic(&warp, false), Some(4), "out");
        assert_eq!(super::warp_graphic(&warp, true), Some(5), "in");
        assert_eq!(super::warp_graphic(&area, true), None, "Time Warp's alone");
    }
}
