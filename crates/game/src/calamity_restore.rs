//! The calamities in play of the original's saved games, restored into the world
//! (`notes/calamities.md` 7): the calamities chunk (kind 11) as `EEPCalamityHelper::Restore`
//! (0053d1b0) reads it, the contagions relinked as `EEContagionManager::RestorePointers`
//! (004af67a) does, and the list handed to the manager as `EEWorld::SetUpGame` does
//! (`FUN_004a90dd`).
//!
//! The original restores each calamity as a plain `EECalamity` whose class comes back from its
//! index, and then gives it its units back by their saved ids (`EEPCalamityHelper::RepairPointers`
//! 0053d255, with every unit in its place): the caster (`+0x48`) from `+0x84` and, where the flag
//! `+0x90` says it had one, the target (`+0x44`) from `+0x80`. A caster id of -1 is a trigger's
//! calamity, which has none. A calamity whose caster or target is not in the world any more is
//! deleted (0053d317, its place in the list cleared, which `FUN_004a90dd` passes over). So:
//!
//! - every blow has its attacker, and an area effect not yet made takes its units for its
//!   caster's player;
//! - a hurricane or a volcano goes on with the storm or the volcano it raised, its target;
//! - a Shield Battery lets its unit go at its end, Time Warp has its unit and Teleport its caster,
//!   whose departure point is in the caster's own record ([`crate::stood`]).
//!
//! The port's calamities count whole milliseconds where `EECalamity` keeps `f32` ones (the
//! elapsed time `+0x68`, the damage clock `+0x70`, the contagion's spread clocks), so each is
//! rounded to the nearest **[port]**; the earthquake's start delay `+0x60` is in seconds.

use crate::calamity::{self, Calamity, Class};
use crate::world::World;
use scenario::calamity_fields::{Calamity as Saved, Chunk, Contagion};

/// What [`World::restore_calamities`] did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Restored {
    /// Calamities put into play.
    pub restored: u32,
    /// Calamities left out: a disease of a file older than 0.30 (`FUN_004a90dd`), a class the
    /// port does not run, values no play reaches, a caster or a target that is gone
    /// (`RepairPointers` 0053d255).
    pub dropped: u32,
}

/// The kinds `FUN_004a90dd` drops from a file older than 0.30: plague, famine and fire.
fn disease(kind: i32) -> bool {
    let disease =
        matches!(kind, calamity::KIND_PLAGUE | calamity::KIND_FAMINE | calamity::KIND_FIRE);
    assert!(!disease || kind != 0, "a ported kind");
    assert!(!disease || kind != calamity::KIND_EARTHQUAKE, "the earthquake is no disease");
    disease
}

/// Whether a file of `version` keeps its diseases (`FUN_004a90dd`: the major word nonzero, or
/// the minor above 29).
fn keeps_diseases((major, minor): (u32, u32)) -> bool {
    let keeps = major != 0 || minor > 0x1d;
    assert!(keeps || major == 0, "every file of a later major keeps them");
    assert!(keeps || minor <= 0x1d, "only 0.29 and older drop them");
    keeps
}

/// A saved `f32` count of milliseconds as it is; `None` outside `0..=maximum` or not a number.
fn milliseconds(value: f32, maximum: u32) -> Option<f32> {
    let within = value >= 0.0 && f64::from(value) <= f64::from(maximum);
    assert!(!within || value.is_finite(), "a number");
    assert!(!within || value.is_sign_positive() || value == 0.0, "a time");
    within.then_some(value)
}

/// The longest calamity life the port restores: an hour, past every record's duration.
const LIFE_MAX: u32 = 3_600_000;

/// A damage clock (`+0x70`), within one period either side as play leaves it.
fn damage_clock(value: f32, class: &Class) -> Option<f32> {
    let period = class.pulse_milliseconds.clamp(1, 1_000_000);
    let within = f64::from(value.abs()) <= f64::from(period);
    assert!(!within || value.is_finite(), "a finite clock");
    assert!(period >= 1, "a period holds it");
    within.then_some(value)
}

/// The port's calamity for a saved one of `class` (its position `class_position`), with its
/// contagion when it has one; `None` for values no play reaches.
pub fn from_original(
    saved: &Saved<'_>,
    contagion: Option<&Contagion<'_>>,
    (class_position, class): (u8, &Class),
) -> Option<(Calamity, u32)> {
    let point = saved.points[0].map(f32::from_bits);
    let player = u8::try_from(saved.word_88).ok()?;
    let usable = point[0].is_finite()
        && point[1].is_finite()
        && usize::from(player) < crate::world::PLAYER_COUNT_MAX
        && class.kind != 0;
    if !usable {
        return None;
    }
    let mut restored = Calamity {
        class: class_position,
        player,
        caster: saved.id_84,
        x: point[0],
        y: point[1],
        elapsed: milliseconds(saved.float_68, LIFE_MAX)?,
        // `+0x64`, the height `Begin` recorded (`crate::calamity_begin`).
        height: Some(saved.floats_58[3]).filter(|h| h.is_finite()).unwrap_or(0.0),
        ..Calamity::default()
    };
    let flags = saved.bytes_8c.map(|b| b != 0);
    let truncated = per_class(&mut restored, saved, contagion, class, flags)?;
    assert_eq!(restored.caster, saved.id_84, "its caster, or none");
    assert!(usize::from(restored.infected_count) <= calamity::INFECTED_MAX, "a bounded list");
    Some((restored, truncated))
}

/// The fields of each class (`notes/calamities.md` 4): what `restored` takes from the saved
/// base fields and its contagion. Returns the infected units left out.
fn per_class(
    restored: &mut Calamity,
    saved: &Saved<'_>,
    contagion: Option<&Contagion<'_>>,
    class: &Class,
    flags: [bool; 5],
) -> Option<u32> {
    let mut truncated = 0;
    match class.kind {
        calamity::KIND_EARTHQUAKE => {
            // `+0x60` is the start delay in seconds (`EECCEarthquake::Update` compares it with
            // the elapsed time × 0.001); `+0x78` the pulse accumulator; `+0x8c` the cracks laid.
            let delay = saved.floats_58[2];
            let finite = delay.is_finite() && (0.0..=600.0).contains(&delay);
            restored.delay = finite.then_some(delay)?;
            let pulse = i32::from_le_bytes(saved.words_78[0].to_le_bytes());
            restored.pulse = Some(pulse).filter(|p| p.abs() <= 1_000_000)?;
            restored.cracked = flags[0];
            // `+0x5c` is the shake's accumulator in seconds (`ShakeCamera_004aa52e`).
            let shake = saved.floats_58[1];
            let held = shake.is_finite() && (0.0..=1_000_000.0).contains(&shake);
            restored.quake.shake = held.then_some(shake)?;
        }
        calamity::KIND_HURRICANE => {
            raised(restored, saved);
            let pulse = i32::from_le_bytes(saved.words_78[0].to_le_bytes());
            restored.pulse = Some(pulse).filter(|p| p.abs() <= 1_000_000)?;
        }
        calamity::KIND_VOLCANO => raised(restored, saved),
        calamity::KIND_MORALE => {
            restored.cracked = flags[0];
            truncated += afflict(restored, target_of(saved).into_iter());
        }
        calamity::KIND_TELEPORT | calamity::KIND_TIME_WARP => {
            displacement(restored, saved, class, flags);
        }
        _ => truncated += contagious(restored, saved, contagion, class, flags)?,
    }
    assert!(restored.storm == u32::MAX || restored.cracked, "a storm comes after its wait");
    Some(truncated)
}

/// The unit a calamity held as its target (`+0x44`): the id `+0x80` where the flag `+0x90` says
/// it had one.
fn target_of(saved: &Saved<'_>) -> Option<u32> {
    let target = (saved.bytes_8c[4] != 0).then_some(saved.id_80);
    assert!(target.is_none_or(|id| id == saved.id_80), "the saved one");
    assert!(target.is_some() || saved.bytes_8c[4] == 0, "none without the flag");
    target
}

/// The storm or the volcano object a calamity had raised, its target; with none it raises one
/// once its wait has passed.
fn raised(restored: &mut Calamity, saved: &Saved<'_>) {
    assert_eq!(restored.storm, u32::MAX, "not looked up yet");
    restored.storm = target_of(saved).unwrap_or(u32::MAX);
    restored.cracked = restored.storm != u32::MAX;
    assert!(restored.afflicted().is_empty(), "a storm holds nobody");
}

/// Teleport and Time Warp. `+0x8c` is the unit lifted, `+0x8d` put back, `+0x7c` -1 a Time Warp with no unit;
/// Time Warp's recorded tile is `+0x3c`, `+0x40`. Teleport's departure point lives in its
/// caster's body (`+0xdc`, `+0xe0`), which [`World::restore_calamities`] takes from the unit; until
/// then it is the place.
fn displacement(restored: &mut Calamity, saved: &Saved<'_>, class: &Class, flags: [bool; 5]) {
    restored.cracked = flags[0];
    restored.returned = flags[1];
    if class.kind == calamity::KIND_TELEPORT {
        restored.home = (restored.x, restored.y);
    } else {
        let tile = saved.words_3c.map(|w| i32::from_ne_bytes(w.to_ne_bytes()).clamp(0, 1 << 16));
        #[allow(clippy::cast_precision_loss, reason = "a tile of the map")]
        let home = (tile[0] as f32, tile[1] as f32);
        restored.home = home;
        // How high its unit stood above the ground as it was lifted (`+0x5c`).
        restored.height = Some(saved.floats_58[1]).filter(|h| h.is_finite()).unwrap_or(0.0);
        // And the yaw it was lifted with (`+0x60`).
        let half = crate::exit_spot::PLAIN_YAW;
        restored.delay = Some(saved.floats_58[2]).filter(|yaw| yaw.abs() <= half).unwrap_or(0.0);
        restored.ended = saved.words_78[1] == u32::MAX || saved.id_80 == u32::MAX;
        afflict(restored, core::iter::once(saved.id_80));
    }
    assert!(restored.home.0.is_finite() && restored.home.1.is_finite(), "a place");
    assert!(class.kind == calamity::KIND_TELEPORT || restored.infected_count == 1, "its unit");
}

/// The contagion classes (famine, plague, fire, the cries and the Resonator): their clocks and
/// infected units. Returns the units left out, or `None` for clocks no play reaches.
fn contagious(
    restored: &mut Calamity,
    saved: &Saved<'_>,
    contagion: Option<&Contagion<'_>>,
    class: &Class,
    flags: [bool; 5],
) -> Option<u32> {
    // The selection is `+0x8c` for the famine and the Resonator, `+0x8d` for the cries (whose
    // `+0x8c` is their second graphic).
    restored.cracked = if class.kind == calamity::KIND_EXTRA_DAMAGE { flags[1] } else { flags[0] };
    if class.kind != calamity::KIND_EXTRA_DAMAGE {
        restored.clock = damage_clock(saved.floats_6c[1], class)?;
    }
    let Some(contagion) = contagion else { return Some(0) };
    if matches!(class.kind, calamity::KIND_PLAGUE | calamity::KIND_FIRE) {
        // A period of 0 spreads every tick and its clock only gains (`World::contagion`).
        let period = class.spread_milliseconds;
        let bound = if period == 0 { LIFE_MAX } else { period };
        restored.spread_clock = milliseconds(contagion.floats_20[0], bound)?;
        restored.since_spread = milliseconds(contagion.floats_20[1], period)?;
    }
    let truncated = afflict(restored, contagion.units());
    assert!(usize::from(restored.infected_count) <= calamity::INFECTED_MAX, "a bounded list");
    Some(truncated)
}

/// Appends `ids` to the calamity's afflicted units in order, as many as it holds; returns how
/// many were left out.
fn afflict(restored: &mut Calamity, ids: impl Iterator<Item = u32>) -> u32 {
    let mut left_out = 0u32;
    for id in ids.take(1 << 16) {
        let at = usize::from(restored.infected_count);
        if at < calamity::INFECTED_MAX {
            restored.infected[at] = id;
            restored.infected_count += 1;
        } else {
            left_out += 1;
        }
    }
    assert!(usize::from(restored.infected_count) <= calamity::INFECTED_MAX, "a bounded list");
    assert!(left_out == 0 || usize::from(restored.infected_count) == calamity::INFECTED_MAX);
    left_out
}

/// The contagion of the calamity at `index` in the chunk: the one that saved that index and
/// holds the calamity's handle (`+0x78`), as `RestorePointers` (004af67a) relinks it and the
/// calamity's update finds it (`FUN_004af5a8`).
pub fn contagion_of<'a>(chunk: &Chunk<'a>, index: u32, saved: &Saved<'_>) -> Option<Contagion<'a>> {
    let handle = saved.words_78[0];
    let found = chunk.contagions().find(|c| c.calamity == index && c.word_1c == handle);
    assert!(found.is_none_or(|c| c.word_1c == handle), "its handle");
    assert!(found.is_none_or(|c| c.calamity < chunk.calamity_count), "a calamity of the chunk");
    found
}

impl World<'_> {
    /// Puts the calamities of an original file's calamities chunk (kind 11, of `version`) into
    /// play, after its units (`notes/calamities.md` 7). Each contagion goes with the calamity
    /// whose index it saved and whose handle (`+0x78`) it holds (`RestorePointers` 004af67a); a
    /// contagion whose calamity is gone is dropped. Only before the first step after a load,
    /// into a world with no calamity yet. A file with more calamities than
    /// [`calamity::CALAMITIES_MAX`], or more units ill of one than [`calamity::INFECTED_MAX`], is
    /// refused.
    pub fn restore_calamities(
        &mut self,
        body: &[u8],
        version: (u32, u32),
    ) -> Result<Restored, scenario::Error> {
        assert_eq!(self.calamity_count, 0, "no calamity in play before the file's");
        let chunk: Chunk<'_> = scenario::calamity_fields::read(body)?;
        let mut done = Restored::default();
        for (index, saved) in (0u32..).zip(chunk.calamities()) {
            let class = u8::try_from(saved.class_index)
                .ok()
                .and_then(|position| Some((position, *self.calamity_class(position)?)));
            let kept = class.filter(|(_, c)| keeps_diseases(version) || !disease(c.kind));
            let contagion = contagion_of(&chunk, index, &saved);
            let made = kept.and_then(|(position, class)| {
                from_original(&saved, contagion.as_ref(), (position, &class))
            });
            let made = made.filter(|_| self.finds_units_of(&saved));
            match made {
                // More than the port holds: a game that left some out would part from its peers'.
                Some((_, truncated))
                    if truncated > 0 || self.calamity_count == calamity::CALAMITIES_MAX =>
                {
                    return Err(scenario::Error::TooLarge);
                }
                Some((mut calamity, _)) => {
                    self.departed_from(&mut calamity);
                    self.append_calamity(calamity);
                    done.restored += 1;
                }
                None => done.dropped += 1,
            }
        }
        assert_eq!(done.restored + done.dropped, chunk.calamity_count, "each one accounted for");
        assert_eq!(self.calamity_count, crate::map::index(done.restored), "the restored in play");
        Ok(done)
    }

    /// Whether a saved calamity's caster and target are in the world, as `RepairPointers`
    /// (0053d255) looks for them: it deletes a calamity with either gone. A trigger's calamity
    /// has no caster (-1), and one without the flag `+0x90` no target.
    fn finds_units_of(&self, saved: &Saved<'_>) -> bool {
        let caster = saved.id_84 == u32::MAX || self.unit(saved.id_84).is_some();
        let target = target_of(saved).is_none_or(|id| self.unit(id).is_some());
        assert!(caster || saved.id_84 != u32::MAX, "only a named caster can be gone");
        assert!(target || saved.bytes_8c[4] != 0, "only a named target can be gone");
        caster && target
    }

    /// Gives a restored Teleport in flight the point its caster left, which the caster's record
    /// holds (`+0xdc`, `+0xe0`; `FUN_004ac57d` writes it).
    fn departed_from(&self, calamity: &mut Calamity) {
        let class = self.calamity_class(calamity.class);
        if class.is_none_or(|c| c.kind != calamity::KIND_TELEPORT) || !calamity.cracked {
            return;
        }
        let left = self.unit(calamity.caster).map(|unit| unit.stood).filter(|s| s.returns());
        calamity.home = left.map_or(calamity.home, |stood| (stood.0, stood.1));
        assert!(calamity.home.0.is_finite() && calamity.home.1.is_finite(), "a place");
        assert!(calamity.caster != u32::MAX || left.is_none(), "a caster's point");
    }

    /// Unit `id`'s morale counters as its record saved them (`EEComplexUnit::Restore` 005e191d
    /// step 12 reads `+0x2c4` and `+0x2c8` straight back): how many Shield Batteries raise it
    /// and how many battle cries or Ion Pulse Cannons lower it. Each count is held to `0..=CALAMITIES_MAX`, the most calamities the port
    /// keeps **[port: the original keeps any `i32`]**. False when no such unit is in the world.
    pub fn restore_morale(&mut self, id: u32, (raised, lowered): (i32, i32)) -> bool {
        let Some(index) = self.index_of(id) else { return false };
        let most = i32::try_from(calamity::CALAMITIES_MAX).expect("a small bound");
        let count = |value: i32| u8::try_from(value.clamp(0, most)).expect("within a byte");
        let unit = &mut self.units[crate::map::index(index)];
        (unit.heartened, unit.shaken) = (count(raised), count(lowered));
        assert!(usize::from(unit.heartened) <= calamity::CALAMITIES_MAX, "a bounded count");
        assert!(usize::from(unit.shaken) <= calamity::CALAMITIES_MAX, "a bounded count");
        true
    }
}

#[cfg(test)]
mod tests {
    //! Chunks built field by field as `EECalamity::Save` (004a82ba) and the contagion manager's
    //! `Save` (004af749) write them, restored into fixture worlds.
    extern crate std;
    use super::*;
    use std::vec::Vec;

    /// One saved calamity's fields, by their offsets in `EECalamity`.
    #[derive(Clone, Copy)]
    struct Fields {
        class: i32,
        point: (f32, f32),
        id_80: u32,
        floats_58: [f32; 4],
        words_78: [u32; 2],
        elapsed: f32,
        id_84: u32,
        player: u32,
        floats_6c: [f32; 2],
        words_3c: [u32; 2],
        flags: [u8; 5],
    }

    const BLANK: Fields = Fields {
        class: 0,
        point: (6.0, 6.0),
        id_80: u32::MAX,
        floats_58: [1.0, 0.0, 0.0, 0.0],
        words_78: [0, 0],
        elapsed: 0.0,
        id_84: u32::MAX,
        player: 1,
        floats_6c: [0.0, 0.0],
        words_3c: [0, 0],
        flags: [0; 5],
    };

    fn put(bytes: &mut Vec<u8>, words: &[u32]) {
        words.iter().for_each(|w| bytes.extend_from_slice(&w.to_le_bytes()));
    }

    /// A chunk of `calamities` and `contagions` (index, units, handle, the two spread clocks).
    fn chunk(calamities: &[Fields], contagions: &[(u32, &[u32], u32, [f32; 2])]) -> Vec<u8> {
        let mut bytes = Vec::new();
        put(&mut bytes, &[u32::try_from(calamities.len()).unwrap()]);
        for c in calamities {
            put(&mut bytes, &[0; 4]);
            put(&mut bytes, &[c.point.0.to_bits(), c.point.1.to_bits(), 0, 0, 0, 0]);
            put(&mut bytes, &[0, c.id_80, u32::from_ne_bytes(c.class.to_ne_bytes())]);
            put(&mut bytes, &c.floats_58.map(f32::to_bits));
            put(&mut bytes, &c.words_78);
            put(&mut bytes, &[c.elapsed.to_bits(), c.id_84, c.player]);
            put(&mut bytes, &c.floats_6c.map(f32::to_bits));
            put(&mut bytes, &c.words_3c);
            put(&mut bytes, &[0]);
            bytes.extend_from_slice(&c.flags);
        }
        put(&mut bytes, &[u32::try_from(contagions.len()).unwrap()]);
        for (index, units, handle, clocks) in contagions {
            put(&mut bytes, &[*index, u32::try_from(units.len()).unwrap()]);
            put(&mut bytes, units);
            put(&mut bytes, &[*handle]);
            put(&mut bytes, &clocks.map(f32::to_bits));
        }
        bytes
    }

    fn plague() -> Class {
        Class {
            kind: calamity::KIND_PLAGUE,
            unit_set: 72,
            damage: 6.0,
            pulse_milliseconds: 3000,
            duration_milliseconds: 300_000,
            spread_radius: 0.9,
            spread_chance: 0.1,
            spread_milliseconds: 1000,
            respects_immunity: true,
            ..Class::default()
        }
    }

    /// A fixture whose citizens (class 2) are of the plague's set 72 and whose calamity
    /// classes are `classes`.
    fn fixture(classes: Vec<Class>) -> crate::world::tests::Fixture {
        let mut fixture = crate::world::tests::Fixture::new();
        fixture.players = 3;
        fixture.classes[2].hit_points = 100;
        let mut sets = std::vec![[0u64; crate::effects::SET_WORDS]; 146];
        sets[72][0] = 1 << 2;
        fixture.sets = sets;
        fixture.calamities = classes;
        fixture
    }

    /// A plague saved in play (the fields of one in the user's saves: 9107.14 ms in, its damage
    /// clock at 107.14 of 3000, its contagion's spread clock at 107.14 and none since) comes
    /// back with its clocks rounded, its two infected units in the saved order, no caster and
    /// the saved player; a contagion naming another calamity's index or handle is not its own.
    /// The next blow lands as the clock says: periods round to nearest, so at 1500 ms on the
    /// clock, 28 ticks on, each unit loses 6.
    #[test]
    fn a_saved_plague_resumes_with_its_clocks_and_units() {
        let mut fixture = fixture(std::vec![plague()]);
        let mut world = fixture.world(3);
        let first = world.spawn(2, 2, 5.5, 5.5, None).unwrap();
        let second = world.spawn(2, 2, 8.5, 6.5, None).unwrap();
        let saved = Fields {
            class: 0,
            id_80: first,
            words_78: [14, 0],
            elapsed: 9107.14,
            id_84: second,
            player: 2,
            floats_6c: [3000.0, 107.1425],
            flags: [0, 0, 0, 0, 1],
            ..BLANK
        };
        let stray: &[u32] = &[second];
        let bytes = chunk(
            &[saved],
            &[
                (1, stray, 14, [0.0, 0.0]),
                (0, stray, 15, [0.0, 0.0]),
                (0, &[first, second], 14, [107.142_65, 0.0]),
            ],
        );
        let done = world.restore_calamities(&bytes, (0, 0xe7)).unwrap();
        assert_eq!(done, Restored { restored: 1, dropped: 0 });
        let restored = world.calamities()[0];
        assert_eq!((restored.elapsed, restored.clock), (9107.14, 107.1425), "as saved");
        assert_eq!(
            (restored.spread_clock, restored.since_spread),
            (107.142_65, 0.0),
            "the contagion's"
        );
        assert_eq!(restored.afflicted(), &[first, second], "in the saved order");
        assert_eq!((restored.caster, restored.player), (second, 2), "its caster's");
        for _ in 0..27 {
            world.step();
        }
        assert_eq!(world.unit(first).unwrap().hit_points, 100, "no blow before 1500 ms");
        world.step();
        assert_eq!(world.unit(first).unwrap().hit_points, 94, "the blow at 1500 ms");
        assert_eq!(world.unit(second).unwrap().hit_points, 94, "on every infected unit");
    }

    /// `FUN_004a90dd` keeps a file's diseases only from version 0.30; an earthquake of any
    /// version comes back with its start delay from seconds (2.714 s), its pulse accumulator and
    /// its cracks laid.
    #[test]
    fn old_files_lose_their_diseases_and_quakes_keep_their_delay() {
        let quake = Class {
            kind: calamity::KIND_EARTHQUAKE,
            pulse_milliseconds: 700,
            radius: 7.0,
            growth_milliseconds: 60_000,
            ..Class::default()
        };
        let mut fixture = fixture(std::vec![plague(), quake]);
        let mut world = fixture.world(3);
        let earthquake = Fields {
            class: 1,
            floats_58: [0.06, 35.7, 2.714_256_8, 0.0],
            words_78: [283, 0],
            elapsed: 60_961.27,
            player: 5,
            flags: [1, 0, 0, 0, 0],
            ..BLANK
        };
        let disease = Fields { elapsed: 50.0, floats_6c: [3000.0, 0.0], ..BLANK };
        let bytes = chunk(&[disease, earthquake], &[]);
        let done = world.restore_calamities(&bytes, (0, 0x1d)).unwrap();
        assert_eq!((done.restored, done.dropped), (1, 1), "the plague left out");
        let restored = world.calamities()[0];
        assert_eq!((restored.class, restored.delay, restored.pulse), (1, 2.714_256_8, 283));
        assert_eq!((restored.elapsed, restored.cracked), (60_961.27, true), "its cracks laid");
        assert_eq!(restored.quake.shake, 35.7, "the shake's accumulator");
        let mut later = fixture.world(3);
        assert_eq!(later.restore_calamities(&bytes, (0, 0x1e)).unwrap().restored, 2, "both");
    }

    /// Values no play reaches are refused one by one: a player past the slots, an elapsed time
    /// that is not a number, a damage clock past its period, and a class the port does not run.
    #[test]
    fn unreachable_values_are_dropped() {
        let mut fixture = fixture(std::vec![plague(), Class::default()]);
        let mut world = fixture.world(3);
        let good = Fields { elapsed: 100.0, floats_6c: [3000.0, 10.0], ..BLANK };
        let bytes = chunk(
            &[
                Fields { player: 99, ..good },
                Fields { elapsed: f32::NAN, ..good },
                Fields { floats_6c: [3000.0, 4000.0], ..good },
                Fields { class: 1, ..good },
                good,
            ],
            &[],
        );
        let done = world.restore_calamities(&bytes, (0, 0xe7)).unwrap();
        assert_eq!((done.restored, done.dropped), (1, 4), "only the good one");
        assert_eq!(world.calamities()[0].elapsed, 100.0, "the good one");
        let mut other = fixture.world(3);
        assert_eq!(
            other.restore_calamities(&bytes[..bytes.len() - 1], (0, 0xe7)).map(|_| ()),
            Err(scenario::Error::Truncated)
        );
    }

    /// A unit's saved morale counters come back as its record holds them, a count past the
    /// port's bound is held to it, a negative one is none, and an id not in the world is refused.
    #[test]
    fn saved_morale_counters_come_back() {
        let mut fixture = fixture(std::vec![plague()]);
        let mut world = fixture.world(3);
        let id = world.spawn(1, 1, 5.5, 5.5, None).unwrap();
        assert!(world.restore_morale(id, (1, 2)), "a unit in the world");
        let unit = *world.unit(id).unwrap();
        assert_eq!((unit.heartened, unit.shaken), (1, 2), "as saved");
        assert!(world.restore_morale(id, (-3, 1000)));
        let unit = *world.unit(id).unwrap();
        assert_eq!((unit.heartened, usize::from(unit.shaken)), (0, calamity::CALAMITIES_MAX));
        assert!(!world.restore_morale(0x7fff_0000, (1, 1)), "no such unit");
    }

    /// `FUN_004a90dd` drops plague, famine and fire from a file older than 0.30 and keeps
    /// every other kind; a file keeps its diseases when its major word is not 0 or its minor
    /// is above 29 (0x1d).
    #[test]
    fn only_old_files_lose_the_three_diseases() {
        for kind in [calamity::KIND_PLAGUE, calamity::KIND_FAMINE, calamity::KIND_FIRE] {
            assert!(disease(kind), "kind {kind}");
        }
        for kind in [
            calamity::KIND_EARTHQUAKE,
            calamity::KIND_HURRICANE,
            calamity::KIND_VOLCANO,
            calamity::KIND_MORALE,
            calamity::KIND_TELEPORT,
            calamity::KIND_TIME_WARP,
            calamity::KIND_AREA_EFFECT,
        ] {
            assert!(!disease(kind), "kind {kind}");
        }
        assert!(!keeps_diseases((0, 29)), "0.29 loses them");
        assert!(keeps_diseases((0, 30)), "0.30 keeps them");
        assert!(keeps_diseases((1, 0)), "a nonzero major keeps them");
        assert!(!keeps_diseases((0, 0)));
    }

    /// A saved millisecond count is kept as it is, and refused when it is negative, not finite
    /// or past its bound (`+0x68` and the contagion clocks are `f32` in the original).
    #[test]
    fn a_saved_count_is_kept() {
        assert_eq!(milliseconds(0.0, 100), Some(0.0));
        assert_eq!(milliseconds(99.6, 100), Some(99.6));
        assert_eq!(milliseconds(100.0, 100), Some(100.0), "the bound itself");
        assert_eq!(milliseconds(100.4, 100), None, "past the bound");
        assert_eq!(milliseconds(-0.1, 100), None, "negative");
        assert_eq!(milliseconds(f32::NAN, 100), None);
        assert_eq!(milliseconds(f32::INFINITY, 100), None);
    }

    /// A damage clock may stand one period either side of 0; the period is the class's pulse,
    /// held from 1 to a million milliseconds.
    #[test]
    fn a_damage_clock_stays_within_a_period() {
        let class = Class { pulse_milliseconds: 3000, ..plague() };
        assert_eq!(damage_clock(-3000.0, &class), Some(-3000.0));
        assert_eq!(damage_clock(2999.5, &class), Some(2999.5), "as saved");
        assert_eq!(damage_clock(3000.5, &class), None, "past one period");
        assert_eq!(damage_clock(f32::NAN, &class), None);
        let instant = Class { pulse_milliseconds: 0, ..plague() };
        assert_eq!(damage_clock(1.0, &instant), Some(1.0), "a period of 0 is held to 1");
        assert_eq!(damage_clock(2.0, &instant), None);
    }

    /// A file with more calamities than the port keeps, or more units ill of one, is refused, and
    /// as many as fit are taken.
    #[test]
    fn a_file_with_more_than_fits_is_refused() {
        for (count, ill, fits) in [
            (calamity::CALAMITIES_MAX, 1, true),
            (calamity::CALAMITIES_MAX + 1, 1, false),
            (1, calamity::INFECTED_MAX, true),
            (1, calamity::INFECTED_MAX + 1, false),
        ] {
            let mut fixture = fixture(std::vec![plague()]);
            let mut world = fixture.world(3);
            let caster = world.spawn(2, 2, 8.5, 6.5, None).unwrap();
            let ids: Vec<u32> =
                (0..u32::try_from(ill).unwrap()).map(|at| 1 << 24 | (1000 + at)).collect();
            let one = Fields { words_78: [14, 0], id_84: caster, player: 2, ..BLANK };
            let bytes = chunk(&std::vec![one; count], &[(0, &ids, 14, [0.0, 0.0])]);
            let done = world.restore_calamities(&bytes, (0, 0xe7));
            assert_eq!(done.is_ok(), fits, "{count} calamities, {ill} ill: {done:?}");
        }
    }
}
