//! Loads the user's calamities (`game/data/db`, git-ignored), if present: the earthquake (record
//! 3) costs 50 power, does 30 damage a pulse scaled by Standard's 2.86 (85 when truncated),
//! pulses every 700 ms, lays 6 cracks, grows to its vortex's 7 tiles over its 70 seconds, sends
//! its first shock at its initial graphic's 3 tiles a second, and strikes "all buildings" (set
//! 101). The famine (record 8) costs 100, strikes units of set 73 within 2 tiles for 250 every
//! 2000 ms after its flies' 5 seconds, and lasts 7 seconds. The plague (record 7) does 6 every
//! 3000 ms, spreads within 0.9 tiles at 0.1 a second to set 72, and lasts 300 seconds. Records
//! the port does not run stay empty. The mech virus (record 19) is a plague doing 60. Fire
//! (record 10) takes half a unit's hit points at once, then 65 every 4000 ms, spreading on that
//! period within 4.3 tiles at 0.1 a second, never to a hostile unit, and lasts 70 seconds. The
//! hurricane (record 4) is cast on water, spawns storm 182 at once (its first graphic is none),
//! and does 100 a second within 5 tiles of it to set 75 for 80 seconds; the anti-matter storm
//! (record 18) is the same class with storm 660. The Shield Battery (record 13) raises its
//! unit's morale for 45 seconds after its graphic (600 ms); the Ion Pulse Cannon (14) and the heroes'
//! battle cries (20 to 22) lower the morale of hostile units of set 86 within one tile for 90
//! seconds, the cannon after 1850 ms, the cries at once (they have no graphics), within their
//! own 7, 8 and 9 tiles. The volcano (record 9) costs 60, raises object 366 after its effect's
//! 10 second delay, throws lava between 2 and 9 tiles, and lasts that delay and the effect's 300
//! seconds. The Resonator (record 17) costs 75, takes hostile units of set 105 within one tile
//! after its beam's second, and every 700 ms strikes each for 7 times its own attack, for 2
//! seconds. Time Warp (record 15) costs 35, reaches 8 tiles, takes a unit of set 84 away after
//! its vortex's 3 seconds and returns it within 5 tiles, for 90 seconds; Teleport (record 16)
//! costs 25, reaches 10,000 tiles, moves its caster after its first graphic's 6 seconds within 5
//! tiles of the place, keeping half its hit points, for 14 seconds.

use game::calamity::{
    CALAMITY_CLASSES_MAX, Class, KIND_AREA_EFFECT, KIND_EARTHQUAKE, KIND_EXTRA_DAMAGE, KIND_FAMINE,
    KIND_FIRE, KIND_HURRICANE, KIND_MORALE, KIND_PLAGUE, KIND_TELEPORT, KIND_TIME_WARP,
    KIND_VOLCANO,
};
use std::{fs, path::PathBuf};

const EARTHQUAKE: usize = 3;
const FAMINE: usize = 8;
const PLAGUE: usize = 7;
const MECH_VIRUS: usize = 19;
const FIRE: usize = 10;
const HURRICANE: usize = 4;
const STORM: usize = 18;
const SHIELD_BATTERY: usize = 13;
const ION_PULSE: usize = 14;
const BATTLE_CRIES: [usize; 3] = [20, 21, 22];
const VOLCANO: usize = 9;
const RESONATOR: usize = 17;
const STANDARD_FACTOR: f32 = 2.86;
const TIME_WARP: usize = 15;
const TELEPORT: usize = 16;

/// The user's calamity classes and how many loaded, or `None` without the user's data.
fn load() -> Option<(Vec<Class>, u32)> {
    let db = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../game/data/db");
    let read = |name: &str| fs::read(db.join(name));
    let (Ok(calamities), Ok(graphics)) = (read("dbcalamity.dat"), read("dbgfxeffects.dat")) else {
        eprintln!("no game/data; skipping");
        return None;
    };
    let mut classes = vec![Class::default(); CALAMITY_CLASSES_MAX];
    let loaded =
        game::calamity::load_classes((&calamities, &graphics), STANDARD_FACTOR, &mut classes)
            .unwrap();
    Some((classes, loaded))
}

#[test]
fn the_morale_powers_load() {
    let Some((classes, loaded)) = load() else { return };
    assert_eq!(loaded, 16, "eleven prophet and mech calamities, the battery, cannon and cries");
    let battery = classes[SHIELD_BATTERY];
    assert_eq!((battery.kind, battery.cost, battery.unit_set), (KIND_MORALE, 50, 85));
    assert!(battery.raises_morale && battery.on_unit());
    assert_eq!(battery.duration_milliseconds, 45_000);
    assert_eq!(battery.wait_milliseconds, 600, "its graphic's lifetime");
    let cannon = classes[ION_PULSE];
    assert_eq!((cannon.kind, cannon.unit_set, cannon.radius), (KIND_EXTRA_DAMAGE, 86, 1.0));
    assert_eq!(cannon.wait_milliseconds, 1850, "both graphics' lifetimes");
    for (cry, range) in BATTLE_CRIES.into_iter().zip([7.0, 8.0, 9.0]) {
        let cry = classes[cry];
        assert_eq!((cry.kind, cry.cost, cry.range), (KIND_EXTRA_DAMAGE, 75, range));
        assert_eq!((cry.wait_milliseconds, cry.duration_milliseconds), (0, 90_000));
        assert!(!cry.respects_immunity && !cry.on_unit());
    }
}

#[test]
fn the_earthquake_loads() {
    let Some((classes, _)) = load() else { return };
    let hurricane = classes[HURRICANE];
    assert_eq!((hurricane.kind, hurricane.object, hurricane.unit_set), (KIND_HURRICANE, 182, 75));
    assert_eq!(
        (hurricane.damage, hurricane.pulse_milliseconds, hurricane.radius),
        (100.0, 1000, 5.0)
    );
    assert_eq!((hurricane.duration_milliseconds, hurricane.wait_milliseconds), (80_000, 0));
    assert!(hurricane.water_only);
    assert_eq!((classes[STORM].kind, classes[STORM].object), (KIND_HURRICANE, 660));
    let fire = classes[FIRE];
    assert_eq!((fire.kind, fire.cost, fire.unit_set), (KIND_FIRE, 75, 83));
    assert_eq!(
        (fire.damage, fire.pulse_milliseconds, fire.spread_milliseconds),
        (65.0, 4000, 4000)
    );
    assert_eq!((fire.spread_radius, fire.spread_chance, fire.infection_percent), (4.3, 0.1, 50));
    assert!(fire.spare_hostile);
    assert_eq!(fire.duration_milliseconds, 70_000);
    let quake = classes[EARTHQUAKE];
    assert_eq!(quake.kind, KIND_EARTHQUAKE);
    assert_eq!(quake.cost, 50);
    assert_eq!((quake.damage, quake.damage_factor), (30.0, 2.86), "30, scaled by 2.86 per blow");
    assert_eq!(quake.pulse_milliseconds, 700);
    assert_eq!(quake.cracks, 6);
    assert_eq!(quake.radius, 7.0);
    assert_eq!(quake.growth_milliseconds, 70_000);
    assert_eq!(quake.travel_lifetime, 300);
    assert_eq!(quake.unit_set, 101);
    assert!(quake.respects_immunity);
    assert_eq!(quake.range, 0.0, "a prophet's own range carries it");
    let famine = classes[FAMINE];
    assert_eq!(famine.kind, KIND_FAMINE);
    assert_eq!((famine.cost, famine.unit_set), (100, 73));
    assert_eq!((famine.radius, famine.damage), (2.0, 250.0), "no variant factor");
    assert_eq!(famine.pulse_milliseconds, 2000);
    assert_eq!((famine.duration_milliseconds, famine.wait_milliseconds), (7000, 5000));
    let plague = classes[PLAGUE];
    assert_eq!(plague.kind, KIND_PLAGUE);
    assert_eq!((plague.cost, plague.unit_set, plague.damage), (100, 72, 6.0));
    assert_eq!((plague.pulse_milliseconds, plague.duration_milliseconds), (3000, 300_000));
    assert_eq!((plague.spread_radius, plague.spread_chance), (0.9, 0.1));
    assert_eq!(classes[MECH_VIRUS].kind, KIND_PLAGUE, "the plague's class");
    assert_eq!(classes[MECH_VIRUS].damage, 60.0);
    let prophets = [EARTHQUAKE, FAMINE, PLAGUE, MECH_VIRUS, FIRE, HURRICANE, STORM];
    let powers = [SHIELD_BATTERY, ION_PULSE, VOLCANO, RESONATOR, TIME_WARP, TELEPORT];
    let ported = [&prophets[..], &powers, &BATTLE_CRIES[..]].concat();
    assert!(classes.iter().enumerate().all(|(p, c)| ported.contains(&p) || c.kind == 0));
}

#[test]
fn the_volcano_and_the_resonator_load() {
    let Some((classes, _)) = load() else { return };
    let volcano = classes[VOLCANO];
    assert_eq!((volcano.kind, volcano.cost, volcano.object), (KIND_VOLCANO, 60, 366));
    assert_eq!((volcano.inner_radius, volcano.radius), (2.0, 9.0));
    assert_eq!(volcano.wait_milliseconds, 10_000, "its effect's delay");
    assert_eq!(volcano.duration_milliseconds, 310_000, "the effect's lifetime and delay");
    assert!(volcano.respects_immunity && !volcano.on_unit());
    let resonator = classes[RESONATOR];
    assert_eq!((resonator.kind, resonator.cost, resonator.unit_set), (KIND_AREA_EFFECT, 75, 105));
    assert_eq!((resonator.radius, resonator.damage, resonator.pulse_milliseconds), (1.0, 7.0, 700));
    assert_eq!((resonator.wait_milliseconds, resonator.duration_milliseconds), (1000, 2000));
    assert_eq!(resonator.range, 8.0);
    assert!(!resonator.respects_immunity && !resonator.on_unit());
}

#[test]
fn teleport_and_time_warp_load() {
    let Some((classes, _)) = load() else { return };
    let warp = classes[TIME_WARP];
    assert_eq!((warp.kind, warp.cost, warp.unit_set, warp.range), (KIND_TIME_WARP, 35, 84, 8.0));
    assert_eq!(
        (warp.radius, warp.wait_milliseconds, warp.duration_milliseconds),
        (5.0, 3000, 90_000)
    );
    assert!(warp.on_unit() && !warp.respects_immunity);
    let teleport = classes[TELEPORT];
    assert_eq!((teleport.kind, teleport.cost, teleport.range), (KIND_TELEPORT, 25, 10_000.0));
    assert_eq!((teleport.radius, teleport.hit_point_share), (5.0, 0.5));
    assert_eq!((teleport.wait_milliseconds, teleport.duration_milliseconds), (6000, 14_000));
    assert!(!teleport.on_unit());
}
