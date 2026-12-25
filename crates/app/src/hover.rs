//! The pointer over the world with no interface mode (`PickHoverPointer_0065029e`,
//! `notes/interface.md` 7.5): chosen from the selection's leader, the selection's kind mask
//! (`crate::kinds`) and the unit under the mouse, each kind's test asked in turn and a later
//! answer replacing an earlier one: the selection's buildings (`0064eb64`), priests and
//! healers (`0064f232`), fishers (`0064f1e0`), citizens (`0064ec5f`) and fighters
//! (`0064f128`).

use crate::kinds;
use crate::pointer;
use game::world::World;

/// One kind's test: the world, the moment, the target and its mask; the pointer or 0.
type Test = fn(&World<'_>, &Look<'_>, u32, u32) -> u8;

/// What the tests need of the moment: the person, the selection and its mask, and whether the
/// unit under the mouse is out of the person's sight (`IsUnitVisibleToPlayer_00631b64` false).
struct Look<'s> {
    player: u8,
    selected: &'s [u32],
    kinds: u32,
    unseen: bool,
}

/// The pointer over `target` (the unit under the mouse, if any) for the person in slot
/// `player` with `selected` selected, its leader first.
pub fn pointer(world: &World<'_>, player: u8, selected: &[u32], target: Option<u32>) -> u8 {
    let mask = kinds::of_selection(world, selected);
    let leader = selected.first().and_then(|id| world.unit(*id));
    let ready = leader.is_some_and(|l| l.hit_points > 0) && mask != 0;
    let (Some(target), true) = (target.and_then(|id| world.unit(id)), ready) else {
        return pointer::NORMAL;
    };
    let unseen = !crate::select::in_sight(world, player, target);
    let look = Look { player, selected, kinds: mask, unseen };
    // A unit a scenario holds (`+0x33b`) is no target.
    if target.frozen {
        return pointer::INVALID;
    }
    let tk = kinds::of_unit(world, target.id);
    let mut chosen = pointer::NORMAL;
    if tk != 0 {
        let leader_heals = selected.first().is_some_and(|id| world.is_healer(*id));
        let tests: [(bool, Test); 5] = [
            (mask & kinds::BUILDING != 0, buildings),
            (mask & kinds::PRIEST != 0 || leader_heals, healers),
            (mask & kinds::FISHER != 0, fishers),
            (mask & kinds::CITIZEN != 0, citizens),
            (mask & kinds::SOLDIER != 0, soldiers),
        ];
        for (asked, test) in tests {
            let answer = if asked { test(world, &look, target.id, tk) } else { 0 };
            if answer != 0 {
                chosen = answer;
            }
        }
    }
    assert!(usize::from(chosen) < pointer::FILES.len(), "a pointer the game has");
    assert!(tk != 0 || chosen == pointer::NORMAL, "a kindless target shows the normal one");
    chosen
}

/// Whether the person is at war with `owner` (`player+0x9e4 + slot·4`, the world's slot 0
/// included, as a scenario may set it).
fn hostile(world: &World<'_>, player: u8, owner: u8) -> bool {
    let hostile = owner != player && world.at_war(player, owner);
    assert!(!hostile || owner != player, "never one's own");
    hostile
}

/// The selection's buildings (`HoverPointerForKind10_0064eb64`): with a member whose mask is
/// the building bit alone and which can strike (`stats+0xd8` above 0), over an enemy at war
/// whose mask is neither 0 nor a resource's: attack (1) when one of those buildings is
/// finished, else invalid (2) when the target is armed itself, else nothing.
fn buildings(world: &World<'_>, look: &Look<'_>, target: u32, tk: u32) -> u8 {
    let Some(on) = world.unit(target) else { return 0 };
    let target_armed = world.kind(on.owner, on.class).attack > 0.0;
    // Whether there is an armed building, and whether one of them is finished (`local_5`,
    // set by the first finished one and kept).
    let mut found: Option<bool> = None;
    for member in look.selected.iter().filter_map(|id| world.unit(*id)) {
        let armed = world.kind(member.owner, member.class).attack > 0.0;
        if kinds::of_unit(world, member.id) == kinds::BUILDING && armed {
            found = Some(found.unwrap_or(false) || !member.foundation);
        }
    }
    let Some(finished) = found else { return 0 };
    if !hostile(world, look.player, on.owner) || tk == kinds::RESOURCE {
        return 0;
    }
    let answer = if finished {
        pointer::ATTACK
    } else if target_armed {
        pointer::INVALID
    } else {
        0
    };
    assert!(answer != pointer::ATTACK || finished, "a finished building attacks");
    answer
}

/// The selection's priests and healers (`HoverPointerForHealers_0064f232`): over one's own or
/// a player at peace, heal (18) when the leader would heal it, and board (11) over one's own
/// transport the selection fits; over an enemy, convert (10) when some priest may convert it,
/// or the protected conversion (16) when an immunity alone stops the first that would, else
/// the attack test.
fn healers(world: &World<'_>, look: &Look<'_>, target: u32, tk: u32) -> u8 {
    let Some(on) = world.unit(target) else { return 0 };
    let Some(class) = world.class(on.class) else { return 0 };
    if !kinds::targetable(class, on.class) {
        return 0;
    }
    assert!(!look.selected.is_empty(), "somebody to heal or convert");
    let leader = look.selected[0];
    if on.owner == look.player || !hostile(world, look.player, on.owner) {
        let mut answer = 0;
        if world.may_heal_now(leader, target) {
            answer = pointer::HEAL;
        }
        if on.owner == look.player && kinds::boards(look.kinds, tk) && !on.foundation {
            answer = pointer::BOARD;
        }
        return answer;
    }
    // The selection in order: the first priest that may convert it gives convert (10), the
    // first held back by a conversion immunity alone the protected conversion (16), whichever
    // comes first (the loop tests the last answer before asking the next unit).
    for id in look.selected.iter().copied() {
        if world.may_convert(id, target) {
            return pointer::CONVERT;
        }
        if world.conversion_protected(id, target) {
            return pointer::PROTECTED_CONVERSION;
        }
    }
    attack_test(world, look, target, tk)
}

/// The selection's fishers (`HoverPointerForGatherers_0064f1e0`): gather (4) over what its
/// first fisher may gather.
fn fishers(world: &World<'_>, look: &Look<'_>, target: u32, _tk: u32) -> u8 {
    let Some(on) = world.unit(target) else { return 0 };
    let Some(class) = world.class(on.class) else { return 0 };
    let first = first_of(world, look.selected, kinds::FISHER);
    let gathers =
        kinds::targetable(class, on.class) && first.is_some_and(|f| world.may_gather(f, target));
    assert!(!gathers || first.is_some(), "a fisher gathers");
    if gathers { pointer::GATHER } else { 0 }
}

/// The selection's citizens (`HoverPointerForCitizens_0064ec5f`): gather (4) over what the
/// first citizen may gather; over an enemy at war with hit points, attack (1) when the first
/// citizen may attack it; over one's own building (or missile base, airport or tower), build
/// (5) while it is out of sight or damaged; over one's own finished transport the selection
/// fits, board (11), or build (5) for a damaged Fortress.
fn citizens(world: &World<'_>, look: &Look<'_>, target: u32, tk: u32) -> u8 {
    let Some(on) = world.unit(target) else { return 0 };
    let Some(class) = world.class(on.class) else { return 0 };
    if !kinds::targetable(class, on.class) {
        return 0;
    }
    let first = first_of(world, look.selected, kinds::CITIZEN);
    if first.is_some_and(|f| world.may_gather(f, target)) {
        return pointer::GATHER;
    }
    if on.owner != look.player {
        if !hostile(world, look.player, on.owner) || on.hit_points == 0 {
            return 0;
        }
        let attacks = first.is_some_and(|f| world.may_attack(f, target));
        return if attacks { pointer::ATTACK } else { 0 };
    }
    let most = world.kind(on.owner, on.class).hit_points;
    let built = tk == kinds::BUILDING || [0x43, 0x42].contains(&on.class) || class_tower(on.class);
    if built && (look.unseen || (on.hit_points > 0 && on.hit_points < most)) {
        return pointer::BUILD;
    }
    if !kinds::boards(look.kinds, tk) || on.foundation {
        return 0;
    }
    let damaged_fortress = class.unit_class == 0x1d && on.hit_points != most;
    assert!(on.owner == look.player, "one's own transport");
    if damaged_fortress { pointer::BUILD } else { pointer::BOARD }
}

/// The selection's fighters (`HoverPointerForSoldiers_0064f128`): over one's own finished
/// transport the selection fits, board (11), or over the path point, patrol (20); over an
/// enemy at war the attack test, whose attack becomes no sight (7) over a unit out of sight
/// when the selection holds a fighter that sees less far than it shoots.
fn soldiers(world: &World<'_>, look: &Look<'_>, target: u32, tk: u32) -> u8 {
    let Some(on) = world.unit(target) else { return 0 };
    let Some(class) = world.class(on.class) else { return 0 };
    if !kinds::targetable(class, on.class) {
        return 0;
    }
    if on.owner == look.player {
        if kinds::boards(look.kinds, tk) && !on.foundation {
            return pointer::BOARD;
        }
        return if tk == kinds::PATH_POINT { pointer::PATROL } else { 0 };
    }
    if !hostile(world, look.player, on.owner) {
        return 0;
    }
    let answer = attack_test(world, look, target, tk);
    let blind = look.unseen && look.kinds & kinds::SHORT_SIGHTED != 0;
    if answer == pointer::ATTACK && blind { pointer::NO_SIGHT } else { answer }
}

/// The attack test (`HoverPointerAttackTest_0064ee0f`): none over a resource, or over a unit
/// in sight with no hit points; else attack (1) when some tester may attack it and lies at or
/// beyond its own minimum range (`class+0x41c`, squared, against the squared distance in three
/// dimensions to the target's point), too close (3) when every tester that may attack it is
/// nearer, and nothing when none may. The testers are the selection's members that hold
/// nothing; a member that holds units (an occupant list, `+0x70` of its second part) is
/// passed over unless it is an airport or a carrier (objects 0x42, 0x7e, 0x7f), whose parked
/// planes are tested each in their own place with their own range. The target's point is
/// the tile's centre (0.5 in from the corner) at the tile's height, or, for a unit whose model
/// is loaded, the model's centre times its scale, placed (`physical+0x158`) **[port: the tile's
/// height is the ground at the centre; a unit stands at its own `x, y, z`]**.
fn attack_test(world: &World<'_>, look: &Look<'_>, target: u32, tk: u32) -> u8 {
    let Some(on) = world.unit(target) else { return 0 };
    if tk == kinds::RESOURCE || (!look.unseen && on.hit_points == 0) {
        return 0;
    }
    let point = aim_point(world, on);
    let (mut found, mut beyond) = (false, false);
    let parked = crate::aircraft_keys::parked_by(world);
    for member in look.selected.iter().filter_map(|id| world.unit(*id)) {
        if found && beyond {
            break;
        }
        let Some(testers) = testers_of(world, &parked, member) else { continue };
        for tester in testers.into_iter().filter(|t| world.may_attack(t.id, target)) {
            found = true;
            let minimum = world.class(tester.class).map_or(0.0, |c| c.minimum_range);
            let (dx, dy, dz) = (tester.x - point[0], tester.y - point[1], tester.z - point[2]);
            beyond |= minimum * minimum <= dx * dx + dy * dy + dz * dz;
        }
    }
    assert!(!beyond || found, "beyond only for a tester that may attack");
    match (found, beyond) {
        (true, true) => pointer::ATTACK,
        (true, false) => pointer::TOO_CLOSE,
        _ => 0,
    }
}

/// Who tests for `member` in the attack test: the member itself when it holds nothing; the
/// planes parked in it when it is an airport or a carrier (`class.airport`, objects 0x42, 0x7e,
/// 0x7f), each judged in its own place; `None` for any other holder (a transport with
/// passengers), which the test passes over.
fn testers_of<'w>(
    world: &World<'_>,
    parked: &std::collections::BTreeMap<u32, Vec<&'w game::units::Unit>>,
    member: &'w game::units::Unit,
) -> Option<Vec<&'w game::units::Unit>> {
    let testers = match parked.get(&member.id) {
        None => Some(vec![member]),
        Some(planes) if world.class(member.class).is_some_and(|c| c.airport) => {
            Some(planes.clone())
        }
        Some(_) => None,
    };
    assert!(parked.contains_key(&member.id) || testers.as_ref().is_some_and(|t| t.len() == 1));
    assert!(testers.as_ref().is_none_or(|t| !t.iter().any(|u| u.id == member.id) || t.len() == 1));
    testers
}

/// The point the attack test measures to: a unit with a model, the model's centre placed
/// (the root sphere's), else its tile's centre at the ground's height there.
fn aim_point(world: &World<'_>, on: &game::units::Unit) -> [f32; 3] {
    if let Some((centre, _)) = world.model_sphere(on.id) {
        if centre.iter().all(|v| v.is_finite()) {
            return centre;
        }
    }
    let (tx, ty) = on.tile();
    #[allow(clippy::cast_precision_loss, reason = "tile coordinates")]
    let (x, y) = (tx as f32 + 0.5, ty as f32 + 0.5);
    let point = [x, y, world.map().height_at(x, y).unwrap_or(0.0)];
    assert!(point.iter().all(|v| v.is_finite()), "a point on numbers");
    point
}

/// The selection's first member whose mask has `bits` (`EEGroup::FindMemberOfKind_005f65b7`).
fn first_of(world: &World<'_>, selected: &[u32], bits: u32) -> Option<u32> {
    let first = selected.iter().copied().find(|id| kinds::of_unit(world, *id) & bits != 0);
    assert!(first.is_none_or(|id| selected.contains(&id)), "a member");
    first
}

/// Whether object `object` is a guard tower (`class+0x61e`).
fn class_tower(object: u16) -> bool {
    object == 47 || (461..=466).contains(&object)
}

#[cfg(test)]
mod tests {
    use crate::{kinds, pointer};
    use game::world::World;

    /// Loads Waterloo's world, or None without the user's game data.
    fn with_waterloo(check: impl FnOnce(&World<'_>)) {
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
        check(&world);
    }

    /// With nothing selected, the pointer is the normal one over anything, and with a selection
    /// it is normal over the ground (`PickHoverPointer_0065029e` returns before asking a
    /// kind's test without a leader and a target).
    #[test]
    fn no_leader_or_no_target_is_the_normal_pointer() {
        with_waterloo(|world| {
            let any = world.units().iter().find(|u| u.alive).unwrap();
            assert_eq!(super::pointer(world, any.owner, &[], Some(any.id)), pointer::NORMAL);
            assert_eq!(super::pointer(world, any.owner, &[], None), pointer::NORMAL);
            assert_eq!(super::pointer(world, any.owner, &[any.id], None), pointer::NORMAL);
            assert_eq!(
                super::pointer(world, any.owner, &[any.id], Some(0xffff_fff0)),
                pointer::NORMAL,
                "a unit that is not there"
            );
        });
    }

    /// A selected citizen over what it may gather shows the gather pointer (`HoverPointerFor
    /// Citizens_0064ec5f`: the first citizen's `CanGatherTarget_00616255`), and over a unit
    /// of its own that is no building and nothing to gather, the normal one.
    #[test]
    fn a_citizen_over_a_resource_gathers() {
        with_waterloo(|world| {
            let citizen = world
                .units()
                .iter()
                .find(|u| u.alive && u.owner > 0 && kinds::of_unit(world, u.id) == kinds::CITIZEN);
            let Some(citizen) = citizen else {
                eprintln!("Waterloo has no citizens; skipping");
                return;
            };
            let resource = world
                .units()
                .iter()
                .find(|u| u.alive && !u.frozen && world.may_gather(citizen.id, u.id));
            let Some(resource) = resource else {
                eprintln!("nothing to gather; skipping");
                return;
            };
            let class = world.class(resource.class).unwrap();
            let shown = super::pointer(world, citizen.owner, &[citizen.id], Some(resource.id));
            let expected = if kinds::targetable(class, resource.class)
                && kinds::of_unit(world, resource.id) != 0
            {
                pointer::GATHER
            } else {
                pointer::NORMAL
            };
            assert_eq!(shown, expected, "over a gatherable");
        });
    }

    /// Whatever the selection and whatever is under the mouse, the answer is a pointer the
    /// game has, and over a unit the person cannot target (a barred class) the answer for a
    /// fighter is never attack. Swept over every unit under a fighter of the largest army.
    #[test]
    fn every_hover_is_a_pointer_the_game_has() {
        with_waterloo(|world| {
            let fighter = world.units().iter().find(|u| {
                u.alive && u.owner > 0 && kinds::of_unit(world, u.id) & kinds::SOLDIER != 0
            });
            let Some(fighter) = fighter else { return };
            let mut seen = std::collections::BTreeSet::new();
            for under in world.units().iter().filter(|u| u.alive).take(2000) {
                let shown = super::pointer(world, fighter.owner, &[fighter.id], Some(under.id));
                assert!(usize::from(shown) < pointer::FILES.len(), "{shown}");
                if let Some(class) = world.class(under.class) {
                    if !kinds::targetable(class, under.class) {
                        assert_ne!(shown, pointer::ATTACK, "a barred class is no target");
                    }
                }
                seen.insert(shown);
            }
            assert!(seen.contains(&pointer::NORMAL), "most things are nothing special: {seen:?}");
        });
    }

    /// The answer is the same however often it is asked: the hover reads the world and writes
    /// nothing (`PickHoverPointer` is a query).
    #[test]
    fn hovering_changes_nothing() {
        with_waterloo(|world| {
            let units: Vec<_> = world.units().iter().filter(|u| u.alive).take(40).collect();
            let leader = units[0];
            for under in &units {
                let first = super::pointer(world, leader.owner, &[leader.id], Some(under.id));
                let second = super::pointer(world, leader.owner, &[leader.id], Some(under.id));
                assert_eq!(first, second);
            }
        });
    }
    /// The attack test's testers: a member holding nothing tests for itself; an airport or a
    /// carrier (a class with `airport`, objects 0x42, 0x7e, 0x7f) is replaced by the planes
    /// parked in it, each judged at its own place; any other holder (a transport with
    /// passengers) is passed over (`FUN_0064ee0f`).
    #[test]
    fn an_airports_parked_planes_test_in_its_place() {
        with_waterloo(|world| {
            let units: Vec<_> = world.units().iter().filter(|u| u.alive).take(3).collect();
            let (member, plane_a, plane_b) = (*units[0], *units[1], *units[2]);
            let airport_class = (0..u16::MAX)
                .take_while(|c| world.class(*c).is_some())
                .find(|c| world.class(*c).is_some_and(|k| k.airport));
            let Some(airport_class) = airport_class else {
                eprintln!("no airport class; skipping");
                return;
            };
            let mut parked = std::collections::BTreeMap::new();
            // Nothing held: the member itself.
            let alone = super::testers_of(world, &parked, &member).unwrap();
            assert_eq!(alone.iter().map(|u| u.id).collect::<Vec<_>>(), [member.id]);
            // A plain holder (its class is no airport) is passed over.
            parked.insert(member.id, vec![&plane_a, &plane_b]);
            let plain = world.class(member.class).is_some_and(|c| c.airport);
            assert!(plain || super::testers_of(world, &parked, &member).is_none(), "passed over");
            // An airport: its planes, in order, each in its own place.
            let mut airport = member;
            airport.class = airport_class;
            let planes = super::testers_of(world, &parked, &airport).unwrap();
            assert_eq!(planes.iter().map(|u| u.id).collect::<Vec<_>>(), [plane_a.id, plane_b.id]);
        });
    }
}
