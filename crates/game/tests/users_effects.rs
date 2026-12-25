//! Loads the user's effects, events and unit sets (`game/data/db`, git-ignored), if present:
//! every table loads, every event's effects lie in the effect table, and the unit set the
//! citizen gathering techs target (92, "Citizens") holds the Citizen.

use game::classes::{CLASS_COUNT_MAX, Class};
use game::effects::{
    Catalog, EFFECT_COUNT_MAX, EVENT_COUNT_MAX, EVENT_EFFECTS_MAX, Effect, Event, SET_WORDS,
    UNIT_SET_COUNT_MAX,
};
use std::{fs, path::PathBuf};

const CITIZENS_SET: i32 = 92;
const CITIZEN: u16 = 32;

#[test]
fn the_catalog_loads() {
    let db = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../game/data/db");
    let read = |name: &str| fs::read(db.join(name));
    let (Ok(objects), Ok(effects_file), Ok(events_file), Ok(sets_file)) =
        (read("dbobjects.dat"), read("dbeffects.dat"), read("dbevents.dat"), read("dbunitset.dat"))
    else {
        eprintln!("no game/data; skipping");
        return;
    };
    let mut classes = vec![Class::default(); CLASS_COUNT_MAX];
    game::classes::load(&objects, &mut classes).unwrap();
    let mut effects = vec![Effect::default(); EFFECT_COUNT_MAX];
    let mut events = vec![Event::default(); EVENT_COUNT_MAX];
    let mut event_effects = vec![0u16; EVENT_EFFECTS_MAX];
    let mut sets = vec![[0u64; SET_WORDS]; UNIT_SET_COUNT_MAX];
    assert_eq!(game::effects::load_effects(&effects_file, &mut effects).unwrap(), 2000);
    assert_eq!(
        game::effects::load_events(&events_file, &mut events, &mut event_effects).unwrap(),
        1500
    );
    let mut scratch = vec![[0u64; SET_WORDS]; UNIT_SET_COUNT_MAX];
    let set_count =
        game::effects::load_sets(&sets_file, &classes, &mut sets, &mut scratch).unwrap();
    let catalog = Catalog {
        effects: &effects,
        events: &events,
        event_effects: &event_effects,
        sets: &sets[..set_count as usize],
        listless: &[],
        areas: &[],
        calamities: &[],
        upgrades: &[],
        upgrade_times: &[],
        graphic_effects: &[],
        graphics: &[],
    };
    let listed: usize = (0..1500).map(|e| catalog.event(e).count()).sum();
    assert_eq!(listed, 976, "every listed effect is in the table");
    assert!(catalog.in_set(CITIZENS_SET, CITIZEN), "the Citizens set holds the Citizen");
    let members = (0..u16::try_from(CLASS_COUNT_MAX).unwrap())
        .filter(|c| catalog.in_set(CITIZENS_SET, *c))
        .count();
    eprintln!("{set_count} unit sets; Citizens has {members} classes");
}
