//! The keys B, A, F and D: the person's airplane of a kind nearest the ground under the mouse
//! (`EEUIESelectClosestAircraft::ProcessEvent` 005d9090, `notes/interface.md` 9.3).
//!
//! The main game form binds the four letters bare and with Shift in hot key group 0
//! (`EEUIFMainGame::EEUIFMainGame` 0064c8b0: B kind 0, A 1, F 2, D 3; `crate::hotkeys`). The
//! command panel's buttons bind their own letters in group 2, each always firing
//! (`UIHotKey+0x35`, `EEUIFMGMainGroup_cpp_00651a19`; a tech's square bare and with Shift,
//! modifier 0xe1, a command's bare only), and `UIForm::UpdateKeyboard` (lle
//! 1007280c) runs the groups from the last down, skipping the lower groups once a higher one has
//! fired; a square's key fires only with its own modifiers (`UIHotKey::FireEvents` lle 10075547
//! compares the modifier state). So a bare letter the panel shows a button for presses that
//! button, and the airplane key fires only when the panel has none; with Shift, only when no
//! tech square of the panel has the letter ([`fires`]).
//!
//! The handler finds the ground under the mouse (`FUN_0051237d`, else the tile's centre from
//! `FUN_00511f4d`), walks the person's units from the first, and keeps the nearest airplane of
//! the kind by the distance to it, or to its holder when parked; with Shift it passes over the
//! airplanes the person's group already holds (`player+0x9c0`, slot 3) and adds the one found
//! (`EEMAlwaysAddUnitToSelectedGroup`, 0x76), else it selects it (`EEMSelectUnit`, 0x48). With
//! none, it plays `dbsounds` 0x3c2 (`crate::game_sounds::NO_AIRPLANE`). The camera stays.

use game::behavior::Target;
use game::units::Unit;
use game::world::World;

/// The four kinds, by the key's number (the event's `+0xc`): each a family (`class+0x4c4`) and
/// the ammunition types (`class+0x4c8`) it takes (`IsAircraftOfKind_005d9298`).
const KINDS: [(i32, &[i32]); 4] =
    [(0x14, &[0x1f]), (0x2a, &[0x1f]), (5, &[0xc]), (5, &[0x28, 0x1e, 0x29])];
/// The keys' letters, by kind, as the panel names its buttons' keys.
const LETTERS: [char; 4] = ['b', 'a', 'f', 'd'];
/// The airplanes' unit class (`class+0x4b4`).
const AIRPLANE: i32 = 3;

const _: () = assert!(KINDS.len() == LETTERS.len(), "a letter a kind");

/// The letter of kind `kind`'s key.
pub fn letter(kind: u8) -> char {
    assert!(usize::from(kind) < KINDS.len(), "one of the four");
    let letter = LETTERS[usize::from(kind)];
    assert!(letter.is_ascii_lowercase(), "a letter");
    letter
}

/// Whether the key of kind `kind` fires while the command panel binds the letters in
/// `panel_letters` (bit 0 `a` to bit 25 `z`) with the modifiers held: bare, every square's;
/// with Shift, the tech squares'.
pub fn fires(kind: u8, panel_letters: u32) -> bool {
    let bit = u32::from(letter(kind)) - u32::from('a');
    let fires = panel_letters >> bit & 1 == 0;
    assert!(bit < 26, "a letter's bit");
    assert!(panel_letters >> 26 == 0, "the 26 letters");
    fires
}

/// Whether `unit` is an airplane of kind `kind` the key may take (`IsAircraftOfKind_005d9298`):
/// of unit class 3, with hit points, alive (`+0x335`), taking orders (not held by a scenario,
/// `+0x33b`), no chained part (`+0x1cc`), of the kind's family and ammunition, and, parked in a
/// holder (`+0x1d8`), at its full hit points, and with no goal or a location goal at its head
/// (`+0x1f0`, whose type byte `+5` must be 1, `EEUGLocation`): one on its way to attack, patrol
/// or anything else keeps it.
pub fn of_kind(world: &World<'_>, unit: &Unit, kind: u8) -> bool {
    let Some((family, ammunition)) = KINDS.get(usize::from(kind)) else { return false };
    let Some(class) = world.class(unit.class) else { return false };
    let free = matches!(unit.goal.target, Target::None | Target::Location { .. });
    let fits = free
        && class.unit_class == AIRPLANE
        && unit.hit_points >= 1
        && unit.alive
        && !unit.frozen
        && unit.container == 0
        && class.family == *family
        && ammunition.contains(&class.ammo_type)
        && (holder(unit).is_none()
            || unit.hit_points == world.kind(unit.owner, unit.class).hit_points);
    assert!(!fits || class.unit_class == AIRPLANE, "only airplanes");
    assert!(!fits || unit.hit_points >= 1, "only the living");
    assert!(!fits || free, "on its way nowhere but a place");
    fits
}

/// The person's airplane of kind `kind` nearest `point` on the ground, by the distance on the
/// map to where it is (its holder's place when parked); the first of the nearest in the
/// person's unit list wins (a strict `<`). With `add`, the airplanes already `selected` are
/// passed over. `None` when there is none.
pub fn nearest(
    world: &World<'_>,
    (player, selected): (u8, &[u32]),
    point: (f32, f32),
    (kind, add): (u8, bool),
) -> Option<u32> {
    assert!(point.0.is_finite() && point.1.is_finite(), "a point on the map");
    let mut best: Option<(f32, u32)> = None;
    for unit in world.units().iter().filter(|u| u.owner == player) {
        if !of_kind(world, unit, kind) || (add && selected.contains(&unit.id)) {
            continue;
        }
        let at = holder(unit).and_then(|h| world.unit(h)).map_or((unit.x, unit.y), |h| (h.x, h.y));
        let distance = (point.0 - at.0).hypot(point.1 - at.1);
        if best.is_none_or(|(d, _)| distance < d) {
            best = Some((distance, unit.id));
        }
    }
    assert!(best.is_none_or(|(d, _)| d >= 0.0), "a distance");
    assert!(best.is_none_or(|(_, id)| world.unit(id).is_some_and(|u| u.owner == player)));
    best.map(|(_, id)| id)
}

/// The living units each holder holds (its occupant list: the planes parked at an airport or a
/// carrier, the passengers of a transport), in the world's order, by the holder's id.
pub fn parked_by<'w>(world: &'w World<'_>) -> std::collections::BTreeMap<u32, Vec<&'w Unit>> {
    let mut held: std::collections::BTreeMap<u32, Vec<&Unit>> = std::collections::BTreeMap::new();
    for unit in world.units().iter().filter(|u| u.alive) {
        if let Some(by) = holder(unit) {
            held.entry(by).or_default().push(unit);
        }
    }
    assert!(held.iter().all(|(by, all)| all.iter().all(|u| u.id != *by)), "never itself");
    held
}

/// What holds a parked airplane (`+0x1d8`): the carrier it rides, else, off the map, its airport.
fn holder(unit: &Unit) -> Option<u32> {
    let carried = matches!(unit.ferry, game::transport::Ferry::Carried { .. });
    let holder = match unit.ferry {
        game::transport::Ferry::Carried { transport } => Some(transport),
        _ if unit.held => unit.airport,
        _ => None,
    };
    assert!(holder.is_none() || unit.held || carried, "a holder holds");
    assert!(holder != Some(unit.id), "never itself");
    holder
}

#[cfg(test)]
mod tests {
    use super::{fires, letter};

    /// The keys' letters by kind, B A F D, and the panel's dispatch: a letter the panel binds
    /// (bare: any square's; with Shift: a tech square's) is the button's, any other the key's.
    #[test]
    fn the_panel_takes_its_own_bare_letters() {
        assert_eq!([0, 1, 2, 3].map(letter), ['b', 'a', 'f', 'd']);
        let b = 1 << 1;
        assert!(!fires(0, b), "the panel's B");
        assert!(fires(1, b), "no A on the panel");
        assert!(fires(3, 0), "an empty panel");
    }

    /// Over Waterloo's world with two airplanes of a kind spawned for player 1: the key takes
    /// the nearer of them to the point; with Shift and the nearer already selected, the
    /// farther; another kind finds neither, and a soldier is no airplane. Once the nearer is
    /// ordered to attack, the key takes the farther.
    #[test]
    fn the_nearest_airplane_of_its_kind() {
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
        let soldier = *world.units().iter().find(|u| u.owner == 1 && u.alive).unwrap();
        assert!((0..4).all(|k| !super::of_kind(&world, &soldier, k)), "a soldier is no airplane");
        // A fighter (kind 0, family 0x14 with ammunition 0x1f) from the classes.
        let fighter = (0..u16::MAX).take_while(|c| world.class(*c).is_some()).find(|c| {
            world
                .class(*c)
                .is_some_and(|k| k.unit_class == 3 && k.family == 0x14 && k.ammo_type == 0x1f)
        });
        let Some(fighter) = fighter else { panic!("the game has fighters") };
        let (x, y) = (soldier.x, soldier.y);
        let near = world.spawn(1, fighter, x + 2.0, y, None).unwrap();
        let far = world.spawn(1, fighter, x + 6.0, y, None).unwrap();
        assert_eq!(super::nearest(&world, (1, &[]), (x, y), (0, false)), Some(near));
        assert_eq!(super::nearest(&world, (1, &[near]), (x, y), (0, true)), Some(far), "Shift");
        assert_eq!(super::nearest(&world, (1, &[near]), (x, y), (0, false)), Some(near));
        assert_eq!(super::nearest(&world, (2, &[]), (x, y), (0, false)), None, "the person's own");
        assert_eq!(super::nearest(&world, (1, &[]), (x, y), (2, false)), None, "another kind");
        // Sent to attack, the nearer one's head goal is no location: the key passes it over.
        let enemy = world.units().iter().find(|u| u.owner == 2 && u.alive).map(|u| u.id).unwrap();
        let action = game::command::Action::Attack { unit: near, target: enemy };
        let tick = world.tick();
        world.submit(game::command::Command { tick, player: 1, sequence: 0, action }).unwrap();
        world.step();
        let goal = world.unit(near).unwrap().goal.target;
        assert!(matches!(goal, game::behavior::Target::Unit { .. }), "attacking: {goal:?}");
        assert_eq!(super::nearest(&world, (1, &[]), (x, y), (0, false)), Some(far), "on its way");
    }

    /// A bare letter is the panel's exactly when its own bit is set: each of the four letters
    /// reads its own bit and no other.
    #[test]
    fn each_letter_reads_its_own_panel_bit() {
        for kind in 0..4u8 {
            let bit = u32::from(letter(kind)) - u32::from('a');
            assert!(!fires(kind, 1 << bit), "the panel's own letter");
            assert!(fires(kind, !(1u32 << bit) & 0x03ff_ffff), "every other letter");
            assert!(fires(kind, 0));
        }
    }

    /// Only kinds 0 to 3 are keys: a letter asked for kind 4 is refused by the assertion, so
    /// the callers never ask (`letter` takes the key's number from the form's four bindings).
    #[test]
    #[should_panic(expected = "one of the four")]
    fn there_is_no_fifth_key() {
        let _ = letter(4);
    }

    /// With no airplane of the kind for the person the key finds nothing, at any point.
    #[test]
    fn nothing_is_found_without_a_world_full_of_airplanes() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let scenario =
            root.join("game/campaigns/EETheBritish/scenarios/een1ve1s_the battle of waterloo.scn");
        if !scenario.exists() || !root.join("game/data/db").exists() {
            eprintln!("no game data; skipping");
            return;
        }
        let path = scenario.to_str().unwrap();
        let mut simulation = crate::sim::Sim::from_path(&root, path).unwrap();
        let world = simulation.world().unwrap();
        let unit = *world.units().iter().find(|u| u.owner == 1 && u.alive).unwrap();
        assert!(!super::of_kind(&world, &unit, 9), "a kind out of range");
        for kind in 0..4 {
            assert!(super::nearest(&world, (1, &[]), (0.0, 0.0), (kind, false)).is_none());
        }
    }

    /// The fighter spawned for a player goes first in the person's order when it ties: of two
    /// at one distance the first in the unit list wins (`<` is strict).
    #[test]
    fn a_tie_goes_to_the_first_in_the_list() {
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
        let soldier = *world.units().iter().find(|u| u.owner == 1 && u.alive).unwrap();
        let fighter = (0..u16::MAX).take_while(|c| world.class(*c).is_some()).find(|c| {
            world
                .class(*c)
                .is_some_and(|k| k.unit_class == 3 && k.family == 0x14 && k.ammo_type == 0x1f)
        });
        let Some(fighter) = fighter else { panic!("the game has fighters") };
        let (x, y) = (soldier.x, soldier.y);
        let first = world.spawn(1, fighter, x + 3.0, y, None).unwrap();
        let _second = world.spawn(1, fighter, x - 3.0, y, None).unwrap();
        assert_eq!(super::nearest(&world, (1, &[]), (x, y), (0, false)), Some(first));
    }
}
