//! Loads the user's tech tree (`game/data/db`, git-ignored), if present, and checks the economy
//! note's worked example (`notes/economy.md` 7): a Clubman costs 30 food and 30 iron and takes
//! 32 seconds, and every unit tech names producers.

use game::techs::{TECH_COUNT_MAX, Tech, find, load};
use std::{fs, path::PathBuf};

const CLUBMAN_TECH: i32 = 1073;
const CLUBMAN: i32 = 20;

#[test]
fn the_clubman_costs_what_the_note_says() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../game/data/db/dbtechtree.dat");
    let Ok(tree) = fs::read(path) else {
        eprintln!("no game/data; skipping");
        return;
    };
    let mut techs = vec![Tech::default(); TECH_COUNT_MAX];
    let count = load(&tree, &mut techs).unwrap() as usize;
    let techs = &techs[..count];
    let clubman = find(techs, CLUBMAN_TECH).unwrap();
    assert_eq!(clubman.costs, [0, 0, 30, 0, 0, 0, 30], "30 food and 30 iron");
    assert_eq!(clubman.build_milliseconds, 32_000);
    assert_eq!(clubman.object, CLUBMAN);
    assert!(clubman.producer_count > 0, "something trains Clubmen");
    eprintln!(
        "{count} techs; the Clubman is made by {:?}",
        &clubman.producers[..clubman.producer_count as usize]
    );
}

/// The Citizen tech's producers are the town centres (`notes/players.md` 9.6): the Town
/// Center (35), the Capitol (41) and object 721; the Settlement (43) is not one. Checked by
/// loading the user's tree and reading the three techs the producer count toggles.
#[test]
fn the_citizen_producers_are_the_town_centres() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../game/data/db/dbtechtree.dat");
    let Ok(tree) = fs::read(path) else {
        eprintln!("no game/data; skipping");
        return;
    };
    let mut techs = vec![Tech::default(); TECH_COUNT_MAX];
    let count = load(&tree, &mut techs).unwrap() as usize;
    let techs = &techs[..count];
    let citizen = find(techs, game::world::CITIZEN_TECH).unwrap();
    assert_eq!(&citizen.producers[..citizen.producer_count as usize], &[35, 41, 721]);
    assert_eq!(find(techs, game::world::CAPITOL_TECH).unwrap().object, 41);
    assert_eq!(find(techs, game::world::SETTLEMENT_TECH).unwrap().object, 43);
    assert!(!citizen.produced_by(43), "a Settlement makes no Citizens");
}

/// No tech names a producer twice, and each building type a computer player counts its units for
/// is itself made by a tech. So the count of the units waiting on a type (`FUN_0046c777`, once
/// for each producer named whose node makes an object) is one a unit, as
/// `game::computer`'s count takes it.
#[test]
fn a_tech_names_each_producer_once() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../game/data/db/dbtechtree.dat");
    let Ok(tree) = fs::read(path) else {
        eprintln!("no game/data; skipping");
        return;
    };
    let mut techs = vec![Tech::default(); TECH_COUNT_MAX];
    let count = load(&tree, &mut techs).unwrap() as usize;
    let techs = &techs[..count];
    for tech in techs {
        let producers = &tech.producers[..tech.producer_count as usize];
        for (at, producer) in producers.iter().enumerate() {
            assert!(!producers[..at].contains(producer), "{} names {producer} twice", tech.id);
        }
    }
    for kind in game::computer::counted_kinds() {
        let made = techs.iter().any(|tech| tech.object == i32::from(kind));
        assert!(made, "type {kind} is made by a tech");
    }
}
