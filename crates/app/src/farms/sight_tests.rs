//! Which farms a player sees, in a world of the user's: skipped, with a note, without `game/`.

use super::Farms;
use game::remembered::{AMOUNT_BIT, Remembered};

/// The Farm's class, and the footprint a side.
const FARM: u16 = 42;

/// An enemy's farm beside the person's own men shows, live; one by its owner's, in land the
/// person has only explored, does not, until the person remembers one there, which shows from
/// memory: unbuilt as it was last seen, though it has been finished since. Its stalks begin to
/// swing on the frame their first step is over, seen or not.
#[test]
fn farms_show_in_sight_or_from_memory() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let scenario =
        root.join("game/campaigns/EETheBritish/scenarios/een1ve1s_the battle of waterloo.scn");
    if !scenario.exists() || !root.join("game/data/db").exists() {
        eprintln!("no game data; skipping");
        return;
    }
    let path = scenario.to_str().unwrap();
    let mut simulation = crate::sim::Sim::from_path(&root, path).unwrap();
    let mut world = simulation.world().unwrap();
    let mut farms = Farms::load(&root, &crate::scene::Drops::default());
    farms.feed(&world, (1, &[]), 0.0);
    let before = farms.drawn.len();
    let mine = *world.units().iter().find(|u| u.owner == 1 && u.alive && !u.held).unwrap();
    let side = world.map().side();
    #[allow(clippy::cast_precision_loss, reason = "a tile of a map")]
    let hidden = (0..side * side)
        .map(|at| (at % side, at / side))
        .filter(|(x, y)| (4..side - 8).contains(x) && (4..side - 8).contains(y))
        .filter(|&(x, y)| {
            (0..36).all(|n| world.map().tile(x + n % 6, y + n / 6).is_some_and(|t| t.on_map))
        })
        .find(|&(x, y)| !super::in_sight(world.map(), 1, (x, y), 5))
        .map(|(x, y)| (x as f32 + 2.5, y as f32 + 2.5))
        .expect("land out of sight");
    let seen = world.spawn(2, FARM, mine.x + 1.0, mine.y + 1.0, None).unwrap();
    let unseen = world.spawn(2, FARM, hidden.0, hidden.1, None).unwrap();
    farms.feed(&world, (1, &[]), 60.0);
    assert_eq!(farms.drawn.len(), before + 1, "the one in sight alone");
    assert!(farms.drawn.iter().all(|f| !f.remembered));
    assert!(farms.sways.contains_key(&seen) && farms.sways.contains_key(&unseen), "both sway");

    let unit = *world.unit(unseen).unwrap();
    let size = world.class(FARM).unwrap().tile_size;
    let corner = view::farm::corner((unit.x, unit.y), size);
    let tile = (u16::try_from(corner.0).unwrap(), u16::try_from(corner.1).unwrap());
    let kept = Remembered {
        id: unseen,
        player: 1,
        owner: 2,
        class: FARM,
        health: 40,
        tile,
        size: u8::try_from(size).unwrap(),
        ..Remembered::default()
    };
    farms.feed(&world, (1, &[kept]), 60.0);
    assert_eq!(farms.drawn.len(), before + 2, "and the one remembered");
    let shown = *farms.drawn.last().unwrap();
    assert!(shown.remembered && shown.stalks.3 == 0, "a site still, in the memory");
    assert_ne!(farms.sways[&unseen], view::farm::Sway::default());
    let built = Remembered { health: 40 | AMOUNT_BIT, ..kept };
    farms.feed(&world, (1, &[built]), 60.0);
    assert!(farms.drawn.last().unwrap().stalks.3 > 0, "seen with its stalks up");
    // Nobody else's memory is the person's.
    farms.feed(&world, (1, &[Remembered { player: 2, ..built }]), 60.0);
    assert_eq!(farms.drawn.len(), before + 1);
}
