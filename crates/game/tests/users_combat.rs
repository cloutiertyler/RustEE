//! The combat note's worked example (`notes/combat.md`, section 7), computed from the user's
//! data (`game/data/db`, git-ignored), if present: a Simple Bowman and a Clubman fighting on
//! level ground, uphill, downhill, and with the difficulty handicap; and the `dbworld` rows the
//! wonders' powers and the computer players' gatherers read.

use game::classes::{CLASS_COUNT_MAX, Class, load};
use game::combat::{HEIGHT_SCALE, Handicap, Stance, Tables};
use rts_engine::scalar::X87;
use std::{fs, path::PathBuf};

const SIMPLE_BOWMAN: usize = 10;
const CLUBMAN: usize = 20;

#[test]
fn the_worked_example_holds() {
    let db = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../game/data/db");
    let read = |name: &str| fs::read(db.join(name));
    let (Ok(objects), Ok(to_hit), Ok(family), Ok(world)) = (
        read("dbobjects.dat"),
        read("dbweapontohit.dat"),
        read("dbfamily.dat"),
        read("dbworld.dat"),
    ) else {
        eprintln!("no game/data; skipping");
        return;
    };
    let mut classes = vec![Class::default(); CLASS_COUNT_MAX];
    load(&objects, &mut classes).unwrap();
    let tables = Tables::load(&to_hit, &family, &world).unwrap();
    let (bowman, clubman) = (&classes[SIMPLE_BOWMAN], &classes[CLUBMAN]);
    let level = tables.elevation(X87::load(0.0), true, 0.0);
    let hit = |a: &Class, t: &Class, e: f32, h: Handicap| tables.damage(a, t, e, h, Stance::Enemy);
    assert_eq!(hit(bowman, clubman, level, Handicap::None), 8, "9 attack - 1 arrow armor");
    assert_eq!(hit(clubman, bowman, level, Handicap::None), 12, "1.5 to-hit x 8 attack");
    let uphill = tables.elevation(X87::load(2.0 * HEIGHT_SCALE), true, 0.0);
    let downhill = tables.elevation(X87::load(-HEIGHT_SCALE), true, 0.0);
    assert_eq!(hit(bowman, clubman, uphill, Handicap::None), 12, "max(8 + 1, 1.5 x 8)");
    assert_eq!(hit(bowman, clubman, downhill, Handicap::None), 6, "min(8 - 1, 6.4), rounded");
    assert_eq!(hit(bowman, clubman, level, Handicap::Stronger), 12, "1.4 x 9 - 1 = 11.6");
    assert_eq!(hit(clubman, bowman, level, Handicap::Stronger), 17, "1.5 x 1.4 x 8 = 16.8");
    assert_eq!(tables.damage(bowman, clubman, level, Handicap::None, Stance::Friendly), 0);
    assert_eq!(tables.damage(bowman, clubman, level, Handicap::None, Stance::FriendlyOrdered), 1);
    // The rows the wonders' powers and the computer players' gatherers read (`FUN_0048e829`):
    // rows 35, 50, 37, 51, 52 and 22 of the user's install.
    assert_eq!(tables.spread_radius, 0.78, "row 35's reach");
    assert_eq!(tables.hit_point_share, 2.0, "row 50's share");
    assert_eq!(tables.healing_points, 9, "row 37's points");
    assert_eq!(tables.healing_factor, 0.5, "row 51's factor");
    assert_eq!(tables.healing_epochs, 1, "row 52's epochs");
    assert_eq!(tables.gatherers_per_site, 6, "row 22's gatherers");
}
