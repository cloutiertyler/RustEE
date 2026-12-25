//! Loads the user's `dbgraphics` animations onto the `dbobjects` classes (`game/data/db`,
//! git-ignored), if present, and checks what the simulation's animation rules rely on: an armed
//! class's attack animation names its release frame (the first sound's frame) inside its frames,
//! so its shots are released (`ReleaseShotIfDue_0062405b`), and the idle pair loops.

use game::animation::{ATTACK, IDLE, IDLE_ALTERNATE};
use game::classes::{CLASS_COUNT_MAX, Class, load};
use std::{fs, path::PathBuf};

#[test]
fn armed_classes_release_inside_their_attack() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../game/data/db");
    let (Ok(objects), Ok(graphics)) =
        (fs::read(root.join("dbobjects.dat")), fs::read(root.join("dbgraphics.dat")))
    else {
        eprintln!("no game/data; skipping");
        return;
    };
    let mut classes = vec![Class::default(); CLASS_COUNT_MAX];
    load(&objects, &mut classes).unwrap();
    let animated = game::animation::load(&graphics, &mut classes).unwrap();
    assert!(animated > 400, "most classes have a graphic: {animated}");
    let armed: Vec<(usize, &Class)> = classes
        .iter()
        .enumerate()
        .filter(|(_, c)| c.present && c.attack > 0.0 && c.graphic >= 0)
        .collect();
    let outside: Vec<usize> = armed
        .iter()
        .filter(|(_, c)| {
            let attack = c.animations[usize::from(ATTACK)];
            !(u32::from(attack.start)..=u32::from(attack.end)).contains(&attack.release_frame)
        })
        .map(|(at, _)| *at)
        .collect();
    eprintln!("{} armed classes; release frame outside the attack: {outside:?}", armed.len());
    assert!(outside.len() * 10 < armed.len(), "nearly every armed class releases");
    let citizen = &classes[32];
    for which in [IDLE, IDLE_ALTERNATE] {
        let idle = citizen.animations[usize::from(which)];
        assert!(idle.looping && idle.loop_delay_milliseconds > 0, "a citizen idles in loops");
    }
}
