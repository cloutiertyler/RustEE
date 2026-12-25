//! The bonzai rush (`EECPDefenseCommander::UpdateBonzaiRush` 00475120 and `BonzaiRush`
//! 0047562c, read in the disassembly; `notes/computer_players.md` 5.4): a computer player with
//! hardly a building left throws every citizen it has at an enemy.
//!
//! Each look of the defence commander comes here once its replenish is done. The timer
//! (`+0x44`) is armed at the first look to the later of attribute 1's two values in minutes, as
//! a game time. From then on, once the player has made a later attack (`+0xf05`), it looks every
//! 80 s: with fewer buildings than attribute 120 (nine), walls and Farms (object 0x2a) not
//! counted, it draws a hostile player and rushes it, and then waits 300 s.
//!
//! The rush, against a player at war with neither of the two out of the game: the enemy's most
//! valued unit ([`super::wonder_response`]'s `most_valued`, `FUN_00470ff5`) is attacked as an
//! enemy wonder is (00472427: the sub-groups re-tasked and a group made), and then every unit of
//! the citizens' classes (6 and 22, so the fishing boats too), class by class in the unit
//! manager's records and walked from the last, gets a goal at the middle of that unit's tile and
//! PrepareToMove (8000): an armed one a player's, on which it fights what it meets; an unarmed
//! one its own, which forbids it to stop. A unit with no hit points, off the map or frozen is
//! passed over (0047574f), so a body left in a record is never sent.

use super::{Computer, Computers};
use crate::behavior::{Facing, Goal, Point, Target, action};
use crate::units::FARM;
use crate::world::World;

/// Between looks, and after a rush.
const LOOK_MS: u32 = 80_000;
const RUSHED_MS: u32 = 300_000;
/// The citizens' unit classes (`EECPUGatherCitizenUnits` 004742a1).
const CITIZENS: [i32; 2] = [6, 22];
/// The citizens one rush sends at most.
const SENT_MAX: u32 = crate::units::UNIT_COUNT_MAX;
const _: () = assert!(LOOK_MS < RUSHED_MS, "a rush waits longer");

/// `player`'s standing buildings, walls and Farms left out (slot 2 of the screen at 00827980,
/// 004741e7, over the unit manager's records).
fn buildings(world: &World<'_>, player: u8) -> u32 {
    let count = world
        .gained_units(player)
        .filter(|u| u.hit_points > 0 && u.class != FARM)
        .filter(|u| crate::units::is_building(world.class_of(u)))
        .filter(|u| !world.rules.catalog.in_set(crate::repair_sites::WALL_SET, u.class))
        .count();
    let count = u32::try_from(count).expect("within the unit table");
    assert!(player != 0, "the world defends nothing");
    assert!(count <= SENT_MAX, "units of the table");
    count
}

/// The goal of a citizen of attack `attack` sent at `tile`.
fn goal(tile: (u16, u16), attack: f32) -> Goal {
    let armed = attack > 0.0;
    let (x, y) = (f32::from(tile.0) + 0.5, f32::from(tile.1) + 0.5);
    let point = Point::exact(x, y, 0.0);
    let facing = Facing::NONE.with_engage(armed);
    assert!(attack.is_finite(), "a class's attack");
    assert_eq!(facing.engage, armed, "only the armed stop to fight");
    let target = Target::Location { x: tile.0, y: tile.1, point, facing };
    Goal { target, player: armed, attempts: 0 }
}

/// Sends every citizen of `player` at `tile`; returns how many went.
fn send_citizens(world: &mut World<'_>, player: u8, tile: (u16, u16)) -> u32 {
    let classes = u16::try_from(world.rules.classes.len()).expect("classes by u16");
    let mut sent = 0u32;
    // The gathered list runs up the classes and up each record; the walk is from its end.
    for object in (0..classes).rev() {
        let citizen = world.class(object).is_some_and(|c| CITIZENS.contains(&c.unit_class));
        if !citizen {
            continue;
        }
        for at in (0..world.record_size(player, object)).rev() {
            let id = world.record(player, object).nth(crate::map::index(at));
            let Some(index) = id.and_then(|id| world.index_of(id)) else { continue };
            let unit = world.units()[crate::map::index(index)];
            // The gathering (004742a1) takes a citizen class's whole record, a body a switch-on
            // registered again (`computer::records`) included; the walk (0047574f to 00475781)
            // then passes over a unit with no hit points (`+0x3c` below 1), one off the map
            // (`+0x1c` -10000: held) and a frozen one (`+0x33b`). A body has none left, so it
            // is never sent. `alive` is the port's word for the same: a unit dies with its hit
            // points emptied.
            if !unit.alive || unit.hit_points == 0 || unit.held || unit.frozen {
                continue;
            }
            assert_eq!(unit.owner, player, "a record holds its player's units");
            let goal = goal(tile, world.class_of(&unit).attack);
            if unit.action == 0 {
                // A unit no script drives takes the plain order **[port]**.
                world.order_move(player, unit.id, tile);
            } else {
                super::order_unit::push(world, index, (goal, action::PREPARE_TO_MOVE), false);
            }
            sent += 1;
        }
    }
    assert!(sent <= SENT_MAX, "each once");
    assert!(player != 0, "a computer player's");
    sent
}

impl Computers<'_> {
    /// The look at the bonzai rush (00475120).
    pub(super) fn bonzai(&self, computer: &mut Computer, world: &mut World<'_>, now: u32) {
        let player = computer.player;
        if computer.bonzai_ms == 0 {
            let delay = self.attributes[1];
            let minutes = u32::try_from(delay.first.max(delay.second)).unwrap_or(0);
            computer.bonzai_ms = minutes.saturating_mul(60_000);
        }
        if !computer.attacked_once || computer.bonzai_ms > now {
            return;
        }
        computer.bonzai_ms = now.saturating_add(LOOK_MS);
        let level = u32::try_from(self.attributes[120].first).unwrap_or(0);
        if buildings(world, player) >= level {
            return;
        }
        // The rush tests the slot's index (00475120): the world's player makes none.
        let enemy = super::defense::random_hostile(world, player);
        if enemy == 0 {
            return;
        }
        self.bonzai_rush(computer, world, enemy);
        computer.bonzai_ms = now.saturating_add(RUSHED_MS);
        assert!(computer.bonzai_ms > now || now == u32::MAX, "the next look is ahead");
        assert!(enemy != player, "an enemy");
    }

    /// The rush at `enemy` (0047562c); returns how many citizens went.
    fn bonzai_rush(&self, computer: &mut Computer, world: &mut World<'_>, enemy: u8) -> u32 {
        let player = computer.player;
        assert!(world.at_war(player, enemy), "the draw takes the hostile");
        // Out (`+0x467`, read by 0047562c): defeated, resigned or decided.
        let out = |slot: u8| world.player(slot).is_none() || world.out(slot);
        if out(enemy) || out(player) {
            return 0;
        }
        let Some(target) = super::wonder_response::most_valued(world, enemy) else { return 0 };
        let Some(aimed) = world.unit(target).copied() else { return 0 };
        let (x, y) = world.anchor(&aimed);
        let tile = (u16::try_from(x).expect("on the map"), u16::try_from(y).expect("on the map"));
        self.attack_wonder(computer, world, (target, enemy));
        let sent = send_citizens(world, player, tile);
        assert!(aimed.owner == enemy || aimed.rebuilt, "the enemy's own");
        sent
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::super::{ATTRIBUTE_COUNT, Attribute, Computers, Difficulty, Roster};
    use super::*;
    use crate::world::tests::Fixture;

    /// The first look arms the timer to attribute 1's later value; after a later attack a
    /// player with fewer buildings than attribute 120 sends its citizens at the enemy's most
    /// valued unit and waits 300 s, and one with enough sends nobody, draws nothing and looks
    /// again in 80 s.
    #[test]
    fn a_player_with_few_buildings_rushes_with_its_citizens() {
        let mut attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        attributes[1] = Attribute { first: 2, second: 1, third: 0.0 };
        attributes[120] = Attribute { first: 2, second: 0, third: 0.0 };
        let roster =
            Roster { citizen: 2, town_center: 4, house: None, barracks: None, soldiers: [None; 4] };
        for (buildings, rushes) in [(1u8, true), (2, false)] {
            let mut fixture = Fixture::sized(32);
            fixture.players = 3;
            (fixture.classes[2].unit_class, fixture.classes[2].attack) = (6, 5.0);
            (fixture.classes[4].unit_class, fixture.classes[4].maximum_velocity) = (2, 0.0);
            // The scored unit needs a tech (`GetTechTreeNode`), which the fixture's class lacks.
            let at = fixture.techs.partition_point(|t| t.id < 9901);
            fixture.techs.insert(at, crate::techs::Tech { id: 9901, ..Default::default() });
            fixture.classes[1].tech_id = 9901;
            let mut world = fixture.world(9);
            world.spawn(2, 1, 40.5, 40.5, None).unwrap();
            let citizen = world.spawn(1, 2, 26.5, 30.5, None).unwrap();
            for at in 0..buildings {
                world.spawn(1, 4, 28.5 + f32::from(at) * 5.0, 26.5, None).unwrap();
            }
            world.set_war(1, 2, true);
            let computers = Computers::new(&world, 1 << 1, &attributes, roster, Difficulty::Medium);
            let mut computer = computers.computer(&world, 1);
            world.computer_state.players[1] = Some(computer);
            world.build_records(true, 0);
            assert_eq!(super::buildings(&world, 1), u32::from(buildings), "counted");
            computers.bonzai(&mut computer, &mut world, 1_000);
            assert_eq!(computer.bonzai_ms, 120_000, "two minutes");
            computers.bonzai(&mut computer, &mut world, 120_000);
            assert_eq!(computer.bonzai_ms, 120_000, "before the later attack");
            computer.attacked_once = true;
            let before = world.random_state();
            computers.bonzai(&mut computer, &mut world, 120_000);
            let unit = *world.unit(citizen).unwrap();
            let sent = matches!(unit.order, crate::units::Order::Move { .. })
                || matches!(unit.goal.target, Target::Location { x: 40, y: 40, .. });
            assert_eq!(sent, rushes, "{buildings} buildings: {unit:?}");
            assert_eq!(world.random_state() != before, rushes, "the enemy is drawn");
            let wait = if rushes { RUSHED_MS } else { LOOK_MS };
            assert_eq!(computer.bonzai_ms, 120_000 + wait);
        }
    }

    /// A citizen removed and then registered again while its body waits for deletion, as A
    /// Change of Heart's trigger 16 does (`RegisterAllPlayerUnits` 0048fab5 walks the player's
    /// list, the dead included), is gathered with its record (004742a1 asks only the class),
    /// but the rush's walk passes over a unit with no hit points (0047574f, `+0x3c` below 1):
    /// the body takes no goal and no action, and the living citizen beside it goes.
    #[test]
    fn a_body_left_in_its_record_is_not_sent() {
        let roster =
            Roster { citizen: 2, town_center: 4, house: None, barracks: None, soldiers: [None; 4] };
        let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        let mut fixture = Fixture::sized(32);
        fixture.players = 3;
        (fixture.classes[2].unit_class, fixture.classes[2].attack) = (6, 5.0);
        let mut world = fixture.world(9);
        let living = world.spawn(1, 2, 26.5, 30.5, None).unwrap();
        let removed = world.spawn(1, 2, 20.5, 30.5, None).unwrap();
        let computers = Computers::new(&world, 1 << 1, &attributes, roster, Difficulty::Medium);
        world.computer_state.players[1] = Some(computers.computer(&world, 1));
        world.build_records(true, 0);
        world.remove_as(world.index_of(removed).unwrap(), crate::units::Killed::Gone);
        world.set_computer_active(1, false);
        world.set_computer_active(1, true);
        let record: std::vec::Vec<u32> = world.record(1, 2).collect();
        assert!(record.contains(&removed) && record.contains(&living), "{record:?}");
        let body = *world.unit(removed).unwrap();
        assert!(!body.alive && body.hit_points == 0, "a body in the record");
        assert_eq!(send_citizens(&mut world, 1, (12, 14)), 1, "the living citizen alone");
        let after = *world.unit(removed).unwrap();
        assert_eq!((after.action, after.goal), (body.action, body.goal), "the body untouched");
        let unit = *world.unit(living).unwrap();
        let sent = matches!(unit.order, crate::units::Order::Move { .. })
            || matches!(unit.goal.target, Target::Location { x: 12, y: 14, .. });
        assert!(sent, "{unit:?}");
    }

    /// The goals: at the middle of the tile, an armed citizen's a player's on which it fights,
    /// an unarmed one's neither.
    #[test]
    fn an_unarmed_citizen_does_not_stop() {
        let armed = goal((7, 9), 5.0);
        let unarmed = goal((7, 9), 0.0);
        assert!(armed.player && !unarmed.player);
        let at = |g: Goal| match g.target {
            Target::Location { x, y, point, facing } => (x, y, point.at((x, y)), facing.engage),
            _ => panic!("a location"),
        };
        assert_eq!(at(armed), (7, 9, (7.5, 9.5), true));
        assert_eq!(at(unarmed), (7, 9, (7.5, 9.5), false));
    }
}
