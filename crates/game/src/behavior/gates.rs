//! Gates (`EEUCGate`, unit class 25; `notes/actions.md` 7): the Gate script's four actions,
//! Closed, Opening, Open and Closing, and the conditions between them. A gate opens when one of
//! its owner's or allies' moving units comes near, or an enemy Trojan Horse does, and closes
//! when none is left near.
//!
//! A gate is five chained units (`crate::chains`): the head (the middle part) runs the
//! opening and closing and copies how far it stands open to the posts at the ends. The doors
//! either side of it have the script too, but are never updated: a unit with one before it in a
//! chain is on no active list (`World::joins_when_placed`). They take the head's action as it
//! enters it (`World::gate_entered`).
//!
//! A friend opens it only when it moves and walks (`class+0x5d4` bit 1): no ship, helicopter or
//! airplane does. Its player locks it with `Action::Lock` (`EEMLockUnlock`), which Locked reads.

use crate::scalar::X87;
use crate::units::Unit;
use crate::world::World;

/// Gate action ids (`FUN_00619030`).
pub mod gate {
    pub const OPEN: u16 = 15000;
    pub const CLOSED: u16 = 15001;
    pub const OPENING: u16 = 15002;
    pub const CLOSING: u16 = 15003;
}

const _: () = assert!(gate::OPENING == 0x3a9a && gate::CLOSING == 0x3a9b, "the original's ids");

/// The gate's actions.
pub(super) const GATE_ACTIONS: [u16; 4] = [gate::OPEN, gate::CLOSED, gate::OPENING, gate::CLOSING];

/// A gate's unit class (`class+0x4b4`, `dbobjects` `unit_class`).
pub const GATE_CLASS: i32 = 25;
/// What a gate opens or closes by in an update (`DAT_00831678`), between 0.0 (`DAT_00831674`)
/// and [`OPEN`]. Five of them open it; closing from there leaves 2^-25 after the fifth, so it
/// closes in six ([`World::gate_work`]).
const OPEN_STEP: f32 = 0.2;
/// How many doors stand beside the head, next after it in its chain.
const DOORS_BESIDE: usize = 2;
/// A gate wholly open (`DAT_00831670`).
pub const OPEN: f32 = 1.0;
/// The unit set of the enemies a gate opens for (`dbunitset` 98, GateOpeners: the Trojan
/// Horse), read when the data is version 99 or later (`FUN_00602d70`).
const GATE_OPENERS: i32 = 98;
/// The radius, in tiles, around the gate in which units are looked for (`DAT_00831684`).
const SEARCH_RADIUS: f32 = 2.5;

// Condition ids (`FUN_00617cfc`).
const IS_OPEN: u16 = 17000;
const IS_CLOSED: u16 = 17001;
const UNIT_IN_OPENING_RANGE: u16 = 17002;
const UNIT_NOT_IN_OPENING_RANGE: u16 = 17003;
const LOCKED: u16 = 17004;
const NOT_LOCKED: u16 = 17005;
const SPECIAL_UNIT_IN_OPENING_RANGE: u16 = 17006;
const SPECIAL_UNIT_NOT_IN_OPENING_RANGE: u16 = 17007;

impl World<'_> {
    /// The action a scripted unit starts in: for a gate, the action its place in the chain
    /// gives it (`gate_start`); Idle for everything else, an airplane included: its class's
    /// `InitializeUnit` (`EEUCAirplane` slot 30, 005fc706, which Ghidra left unsplit) calls
    /// `EEUnitClass::InitializeUnit` (0062113b, `SetAction(5000)` and the entry), then only
    /// adds its population to its air traffic control (`ATC+0x1c`) and clears `+0x210`.
    pub(crate) fn initial_action(&self, unit: &Unit) -> u16 {
        let gate = self.class_of(unit).unit_class == GATE_CLASS
            && self.table(unit).is_some_and(|t| t.action(gate::CLOSED).is_some());
        let action = if gate { self.gate_start(unit) } else { super::action::IDLE };
        assert!(action != 0, "a scripted unit is always in an action");
        assert!(!gate || self.class_of(unit).maximum_velocity <= 0.0, "a gate stands still");
        action
    }

    /// A gate part's first action: Closed for the head (`EEUCGate::InitializeUnit` 006032cc,
    /// a part with a part after it and none before) and for the doors either side of it, which
    /// the build sets Closed (`FUN_006022e3`); Idle for the posts at the ends, and for a gate
    /// unit in no chain, as `EEUCBuilding::InitializeUnit` leaves it. A loaded part then takes
    /// its record's opening and action, any its script has (`EEComplexUnit::Restore` 005e191d,
    /// `crate::restore`'s `gate_of` and `action_of`), so this start stands only where the
    /// record names none the script has.
    fn gate_start(&self, unit: &Unit) -> u16 {
        let index = self.index_of(unit.id);
        let post = index.is_some_and(|i| self.gate_post(i));
        let chained = unit.container != 0 || unit.next != 0;
        let action = if chained && !post { gate::CLOSED } else { super::action::IDLE };
        assert!(
            !crate::chains::heads_chain(unit) || action == gate::CLOSED,
            "a head starts Closed"
        );
        assert!(chained || action == super::action::IDLE, "a lone gate unit idles");
        action
    }

    /// Answers a gate condition (`EEUCGate::EvaluateCondition` 006035fc), or `None` when the
    /// id is not one of the gate's.
    pub(super) fn gate_condition(&self, index: u32, id: u16) -> Option<bool> {
        let unit = &self.units()[crate::map::index(index)];
        let holds = match id {
            IS_OPEN => unit.gate_open.to_bits() == OPEN.to_bits(),
            IS_CLOSED => unit.gate_open.to_bits() == 0,
            UNIT_IN_OPENING_RANGE | UNIT_NOT_IN_OPENING_RANGE => {
                self.opener_near(unit, false) == (id == UNIT_IN_OPENING_RANGE)
            }
            LOCKED => unit.locked,
            NOT_LOCKED => !unit.locked,
            SPECIAL_UNIT_IN_OPENING_RANGE | SPECIAL_UNIT_NOT_IN_OPENING_RANGE => {
                self.opener_near(unit, true) == (id == SPECIAL_UNIT_IN_OPENING_RANGE)
            }
            _ => return None,
        };
        assert!((0.0..=OPEN).contains(&unit.gate_open));
        assert!((IS_OPEN..=SPECIAL_UNIT_NOT_IN_OPENING_RANGE).contains(&id));
        assert!(id != LOCKED || holds == unit.locked, "Locked reads the flag");
        Some(holds)
    }

    /// Whether a unit the gate opens for stands near it (`FUN_00602ecd`; with `special`, only
    /// enemy gate openers count, `FUN_00602d70`). The units looked at stand within 2.5 tiles of
    /// the gate unit. Friends are the owner's and its allies' units that move and walk
    /// (`class+0x5d4` bit 1, 00602fe1), so nothing that flies over opens it; enemies count only
    /// when in the GateOpeners set. Near is a squared distance to one of three parts (the
    /// unit itself, the one after it and the one after that: for the head, the three doors) of
    /// at most half the unit's inner collision radius plus one: the original compares the
    /// squared distance with that sum unsquared.
    fn opener_near(&self, gate: &Unit, special: bool) -> bool {
        assert!(gate.alive, "only a standing gate looks");
        let index = self.index_of(gate.id).expect("a living gate is indexed");
        let second = self.chain_next(index);
        let third = second.and_then(|s| self.chain_next(s));
        let points = [Some(index), second, third].map(|p| {
            p.map(|at| (self.units[crate::map::index(at)].x, self.units[crate::map::index(at)].y))
        });
        // `FindUnitsInCircle_00635f39`'s test and `UnitSquaredDistance2D_00406d5e`: unrounded.
        let apart = |unit: &Unit, (x, y): (f32, f32)| {
            let (dx, dy) = (X87::load(unit.x) - x, X87::load(unit.y) - y);
            dy * dy + dx * dx
        };
        let mut found = false;
        // Only the units near are asked, in any order: the question is whether one is there.
        let around = crate::lookup::around((gate.x, gate.y), SEARCH_RADIUS);
        self.each_near(around, &mut |_, other| {
            let squared = apart(other, (gate.x, gate.y));
            if found
                || !other.alive
                || other.held
                || other.hit_points == 0
                || other.id == gate.id
                || squared > SEARCH_RADIUS * SEARCH_RADIUS
            {
                return;
            }
            let class = self.class_of(other);
            let opener = self.rules.catalog.in_set(GATE_OPENERS, other.class);
            let counts = if special {
                // The opener's owner at war with the gate's.
                other.owner != gate.owner && self.at_war(other.owner, gate.owner) && opener
            } else if other.owner == gate.owner || !self.at_war(gate.owner, other.owner) {
                let walks = super::repath::WALKING_CLASSES.contains(&class.unit_class);
                class.maximum_velocity > 0.0 && walks
            } else {
                opener
            };
            let reach = (X87::load(class.inner_collision_sphere) * 0.5 + 1.0).store();
            let near =
                |point: Option<(f32, f32)>| point.is_some_and(|at| apart(other, at) <= reach);
            found = counts && points.iter().any(|p| near(*p));
        });
        assert!((0.0..=OPEN).contains(&gate.gate_open));
        assert!(!found || self.unit_count > 1, "an opener is another living unit");
        found
    }

    /// A gate enters an action (`EEUCGate::EnterAction` 006031b9). Opening and Closing sound
    /// (`dbsounds` 0x1e1 through the part's placement), which the view hears (`crate::noises`)
    /// and nothing reads back. Each of the gate's four then sets the same action, without its
    /// entry, on the unit after this one and the one after that (006032af to 006032c0): the
    /// head's two doors. So the three doors are always in one action, and all let a unit through
    /// or none does.
    pub(super) fn gate_entered(&mut self, index: u32, entered: u16) {
        let unit = self.units()[crate::map::index(index)];
        if self.class_of(&unit).unit_class != GATE_CLASS {
            return;
        }
        assert!(unit.alive, "the dead enter nothing");
        if entered == gate::OPENING || entered == gate::CLOSING {
            self.note_noise(crate::noises::GATE, (unit.x, unit.y));
        }
        if !GATE_ACTIONS.contains(&entered) {
            return;
        }
        let mut at = index;
        for _ in 0..DOORS_BESIDE {
            // The original reads both links without asking: a gate always has them.
            let Some(door) = self.chain_next(at) else { break };
            self.unit_mut(door).action = entered;
            at = door;
        }
        assert_eq!(self.units()[crate::map::index(at)].action, entered, "the doors as the head");
    }

    /// A gate's update (`EEUCGate::UpdateUnit` 00603790): the head of a gate's chain, opening
    /// or closing, adds or takes away 0.2, up to 1 or down to 0, stored each time (00603829),
    /// so the rounding decides when it is shut: from wholly open the fifth update leaves 2^-25
    /// and the sixth 0, and the conditions compare exactly (0060361a). It gives the value to
    /// the two posts (`FUN_006030ea`, the one before the chain's last, and the last,
    /// `FUN_0060310e`). The doors keep theirs.
    pub(super) fn gate_work(&mut self, index: u32) {
        let unit = self.units()[crate::map::index(index)];
        if !crate::chains::heads_chain(&unit) {
            return;
        }
        let open = match unit.action {
            gate::OPENING => (X87::load(unit.gate_open) + OPEN_STEP).store().min(OPEN),
            gate::CLOSING => (X87::load(unit.gate_open) - OPEN_STEP).store().max(0.0),
            _ => return,
        };
        self.unit_mut(index).gate_open = open;
        let last = self.chain_last(index);
        if let Some(before) = self.chain_container(last) {
            self.unit_mut(before).gate_open = open;
        }
        self.unit_mut(last).gate_open = open;
        assert!((0.0..=OPEN).contains(&open), "between closed and open");
        assert!((open > unit.gate_open) <= (unit.action == gate::OPENING), "the action's way");
    }
}

#[cfg(test)]
pub(crate) mod tests {
    extern crate std;
    use super::super::{Behaviors, Stance};
    use super::*;
    use crate::world::tests::Fixture;
    use std::vec;

    /// The game's gate script, the Simple Building include left out.
    pub(crate) const SCRIPT: &[u8] = b"
        Open { allof(Locked,SpecialUnitNotInOpeningRange) true(Closing) UnitNotInOpeningRange true(Closing) }
        Closed { SpecialUnitInOpeningRange true(Opening) allof(NotLocked,UnitInOpeningRange) true(Opening) }
        Opening { allof(Locked,SpecialUnitNotInOpeningRange) true(Closing) UnitNotInOpeningRange true(Closing) IsOpen true(Open) }
        Closing { SpecialUnitInOpeningRange true(Opening) allof(NotLocked,UnitInOpeningRange) true(Opening) IsClosed true(Closed) }
    ";

    /// The wall piece class of the gate fixture, in unit set 9.
    pub(crate) const WALL: u16 = 3;
    /// The gate class of the gate fixture.
    pub(crate) const GATE: u16 = 4;

    /// A fixture with class 4 a gate driven by the script (the fixture's town center made one),
    /// class 3 a wall piece of 100 hit points in unit set 9 (the fixture's tree made one),
    /// class 1 (the fighter) a mover, and class 2 in the GateOpeners set (unit set 98).
    pub(crate) fn gate_fixture() -> Fixture {
        let mut fixture = Fixture::new();
        fixture.players = 3;
        fixture.classes[4].unit_class = GATE_CLASS;
        fixture.classes[4].tile_size = 1;
        fixture.classes[4].behavior_group = 1;
        fixture.classes[3].unit_class = 2;
        fixture.classes[3].hit_points = 100;
        fixture.classes[3].resource_amount = 0;
        fixture.classes[3].resource_type = 0;
        fixture.classes[3].tile_size = 1;
        fixture.classes[2].inner_collision_sphere = 0.3;
        // The gate opener is unarmed, so it stays where it is put.
        (fixture.classes[2].attack, fixture.classes[2].combat_type) = (0.0, None);
        fixture.sets = vec![[0u64; crate::effects::SET_WORDS]; 99];
        fixture.sets[usize::try_from(GATE_OPENERS).unwrap()][0] = 1 << 2;
        fixture.sets[9][0] = 1 << WALL;
        // Class 5: the next epoch's gate, twice as strong.
        let mut stronger = fixture.classes[4];
        stronger.hit_points = fixture.classes[4].hit_points * 2;
        fixture.classes.push(stronger);
        fixture
    }

    /// Runs `body` with the gate fixture's world, the gate script given to the gate class.
    pub(crate) fn with_gate(body: impl FnOnce(&mut World<'_>)) {
        with_gate_script(SCRIPT, body);
    }

    /// Runs `body` with the gate fixture's world, `script` given to the gate class.
    pub(crate) fn with_gate_script(script: &[u8], body: impl FnOnce(&mut World<'_>)) {
        with_gate_world(script, |_| {}, body);
    }

    /// [`with_gate_script`], the fixture given to `adjust` before the world is made.
    fn with_gate_world(
        script: &[u8],
        adjust: impl FnOnce(&mut Fixture),
        body: impl FnOnce(&mut World<'_>),
    ) {
        let (mut actions, mut transitions, mut conditions) = (
            vec![tai::Action::default(); 16],
            vec![tai::Transition::default(); 32],
            vec![0u16; 64],
        );
        let storage = tai::Storage {
            actions: &mut actions,
            transitions: &mut transitions,
            conditions: &mut conditions,
        };
        let gate_table = tai::load(script, &mut |_| None, storage).unwrap();
        assert!(super::super::scriptable(&gate_table));
        let (mut idle_actions, mut idle_transitions, mut idle_conditions) =
            (vec![tai::Action::default(); 4], vec![tai::Transition::default(); 4], vec![0u16; 4]);
        let storage = tai::Storage {
            actions: &mut idle_actions,
            transitions: &mut idle_transitions,
            conditions: &mut idle_conditions,
        };
        let idle = tai::load(b"", &mut |_| None, storage).unwrap();
        let tables = [idle, gate_table];
        let stances = [Stance::default()];
        let mut fixture = gate_fixture();
        adjust(&mut fixture);
        let mut world = fixture.world(3);
        world.set_behaviors(Behaviors { tables: &tables, stances: &stances });
        body(&mut world);
    }

    /// Lays five wall pieces of `owner` along x centred on `(x, y)` and builds a gate over
    /// them; returns the parts' ids, part 0 first.
    pub(crate) fn gate_at(world: &mut World<'_>, owner: u8, (x, y): (i32, i32)) -> [u32; 5] {
        for dx in -2..=2 {
            #[allow(clippy::cast_precision_loss, reason = "a small map")]
            let at = ((x + dx) as f32 + 0.5, y as f32 + 0.5);
            world.spawn(owner, WALL, at.0, at.1, None).unwrap();
        }
        world.build_gate(owner, GATE, (x, y), 1).unwrap()
    }

    /// A projectile's attack goal on a gate's door is made on a part (`EEUGAttackUnit`, 0060ad45,
    /// 0060adb3 to 0060ade8): the launch's (006205ef) on the part `PickGateChainPart_006311a8`
    /// picks from where the projectile is made, and the one pushed on a unit it crosses
    /// (00608068) on the part picked from where it is by then, which its end strikes. A goal on
    /// a part already stays.
    #[test]
    fn a_projectile_at_a_gate_flies_at_a_part() {
        let archers = |fixture: &mut Fixture| {
            let mut arrow = fixture.classes[1];
            (arrow.unit_class, arrow.acceleration, arrow.projectile) = (9, 9.8, 0);
            fixture.classes.push(arrow);
            (fixture.classes[1].range, fixture.classes[1].projectile) = (9.0, 6);
        };
        with_gate_world(SCRIPT, archers, |world| {
            world.set_war(2, 1, true);
            let parts = gate_at(world, 1, (6, 5));
            let slot = |world: &World<'_>, id| world.index_of(id).unwrap();
            let (head, right) = (slot(world, parts[2]), slot(world, parts[4]));
            let archer = world.spawn(2, 1, 3.5, 8.5, None).unwrap();
            let archer = slot(world, archer);
            world.strike(archer, head);
            world.strike(archer, right);
            assert_eq!(world.shots()[0].target, parts[0], "the nearest to the archer");
            assert_eq!(world.shots()[1].target, parts[4], "a part is kept");
            let struck = world.crossed_goal(0, head, [9.0, 6.5, 0.5]);
            assert_eq!(struck, right, "the nearest to the arrow");
            assert_eq!(world.shots()[0].target, parts[4], "its goal's now");
        });
    }

    /// A goal made against the head of a chain aims at the part picked but stands on the tile of
    /// the head it was asked for until it stores a point of its own (0060ad45: `+0x34` from
    /// the part, 0060adfc; `+0x20` from the unit asked, 0060ae19), whether it heads the queue or
    /// waits; an order's copy, asked for the part (0060b017), stands on the part's. NeoEE's
    /// Mech Fury in air game 9003 (tick 10,096) aims at tile (60, 63) from the point
    /// (60.5, 65.5), so it slides round no comrade until it has asked its destination.
    #[test]
    fn an_attack_on_a_chain_stands_on_the_part_asked_for() {
        with_gate_world(
            SCRIPT,
            |_| {},
            |world| {
                world.set_war(2, 1, true);
                let parts = gate_at(world, 1, (6, 5));
                let id = world.spawn(2, 1, 3.5, 8.5, None).unwrap();
                let at = world.index_of(id).unwrap();
                let attack = |id, tile| super::super::Goal {
                    target: super::super::Target::Unit { id, tile },
                    player: false,
                    attempts: 0,
                };
                let part = attack(parts[0], (4, 5));
                let stands = |world: &World<'_>| {
                    let unit = world.units()[crate::map::index(at)];
                    (unit.goal, unit.approach, unit.lead_height, world.head_point(&unit))
                };
                let asked = (part, Some((6.5, 5.5)), Some(0.0), (6.5, 5.5, 0.0));
                let copied = (part, None, None, (4.5, 5.5, 0.0));
                world.push_goal(at, attack(parts[2], (6, 5)), false);
                assert_eq!(stands(world), asked, "pushed on the gate");
                world.push_goal(at, part, false);
                assert_eq!(stands(world), copied, "asked for the part itself");
                world.append_goal(at, attack(parts[2], (6, 5)));
                assert_eq!(stands(world), copied, "the head keeps its own");
                world.goal_come_up(at);
                assert_eq!(stands(world), asked, "come up");
                world.give_order(at, attack(parts[2], (6, 5)), false);
                assert_eq!(stands(world), asked, "ordered alone");
                world.give_copied_order(at, part, false);
                assert_eq!(stands(world), copied, "a group's copy");
            },
        );
    }

    /// Work on an open gate's post is work on the gate (0060d7a5 follows `+0x1cc` up), and a
    /// gate costs nothing, so a negative second step passes `CanAffordRepair` and takes its hit
    /// points, to 0 and below if it had few (`SetHitPoints_00616f30` stores the signed number).
    #[test]
    fn a_gate_is_repaired_through_its_post() {
        let free = |fixture: &mut Fixture| {
            fixture.classes[2].repair_rate = 1.6;
            fixture.techs.iter_mut().for_each(|tech| tech.costs = [0; 7]);
        };
        with_gate_world(SCRIPT, free, |world| {
            let parts = gate_at(world, 1, (6, 5));
            let head = world.chain_head(world.index_of(parts[0]).unwrap());
            let last = world.chain_last(head);
            let post = world.units()[crate::map::index(last)];
            let citizen = world.spawn(1, 2, 3.5, 3.5, None).unwrap();
            let by = world.index_of(citizen).unwrap();
            for (health, work, after) in [
                (300, super::super::Work::default(), 310),
                (300, super::super::Work { counted: true, smoothed: false, first: 26 }, 294),
                (6, super::super::Work { counted: true, smoothed: false, first: 26 }, 0),
                (3, super::super::Work { counted: true, smoothed: false, first: 26 }, -3),
            ] {
                world.unit_mut(head).hit_points = health;
                let target = super::super::Target::Build {
                    site: post.id,
                    repair: true,
                    work,
                    class: post.class,
                };
                let unit = world.unit_mut(by);
                unit.goal = super::super::Goal { target, player: true, attempts: 0 };
                unit.timer_milliseconds = 1;
                world.build_tick(by, post.id);
                let healed = world.units()[crate::map::index(head)].signed_hit_points();
                assert_eq!(healed, after, "from {health}");
                let untouched = world.units()[crate::map::index(last)].hit_points;
                assert_eq!(untouched, post.hit_points, "the post itself is not the site");
            }
        });
    }

    /// A gate a repair left at 0 hit points or fewer stands (`crate::units::Unit::spent`): blows
    /// do nothing to it (006172bc) and its attackers find it destroyed (0060b5cb), its owner
    /// cannot delete it (004b7ed0), it is not made whole by time, and its term of the checksum is
    /// its signed number. Its builders go on below 0 and give up at exactly 0 (0060d4fd). A save
    /// keeps it, the original's too.
    #[test]
    fn a_gate_repaired_to_nothing_stands() {
        let free = |fixture: &mut Fixture| {
            fixture.classes[2].repair_rate = 1.6;
            fixture.techs.iter_mut().for_each(|tech| tech.costs = [0; 7]);
        };
        with_gate_world(SCRIPT, free, |world| {
            let parts = gate_at(world, 1, (6, 5));
            let head = parts[2];
            let at = world.index_of(head).unwrap();
            let enemy = world.spawn(0, 1, 6.5, 8.5, None).unwrap();
            world.set_war(0, 1, true);
            let foe = world.index_of(enemy).unwrap();
            let citizen = world.spawn(1, 2, 3.5, 3.5, None).unwrap();
            let by = world.index_of(citizen).unwrap();
            world.step();
            let whole = world.original_unit_term(world.unit(head).unwrap()).unwrap();
            let full = world.unit(head).unwrap().hit_points;
            for (below, gives_up) in [(0u32, true), (3, false)] {
                (world.unit_mut(at).hit_points, world.unit_mut(at).sunk) = (0, below);
                let gate = *world.unit(head).unwrap();
                assert!(gate.spent() && !gate.standing(), "it stands with none");
                let term = world.original_unit_term(&gate).unwrap();
                assert_eq!(whole.wrapping_sub(term), full + below, "signed");
                world.harm(at, 500, enemy);
                world.strike(foe, at);
                world.order_delete(1, head);
                assert_eq!(*world.unit(head).unwrap(), gate, "nothing touches it");
                let target = super::super::Target::Unit { id: head, tile: (6, 5) };
                world.unit_mut(foe).goal = super::super::Goal { target, player: true, attempts: 0 };
                assert!(world.condition(foe, 2003), "destroyed, to its attacker");
                let target = super::super::Target::build(head, true, GATE);
                world.unit_mut(by).goal = super::super::Goal { target, player: true, attempts: 0 };
                assert_eq!(world.condition(by, 2001), gives_up, "at {below} below");
                let mut bytes = vec![0u8; 1 << 22];
                let length = crate::save::save(world, &mut bytes).unwrap() as usize;
                let mut second = gate_fixture();
                free(&mut second);
                let mut loaded = second.world(1);
                crate::save::load(&mut loaded, &bytes[..length]).unwrap();
                let read = loaded.unit(head).unwrap();
                assert_eq!((read.hit_points, read.sunk, read.alive), (0, below, true), "saved");
                let missing = full + below;
                assert!(world.repair_step(at, by, false) <= missing, "from below 0");
                for _ in 0..30 {
                    world.unit_mut(by).goal = super::super::Goal::default();
                    world.step();
                }
                assert!(world.unit(head).unwrap().spent(), "no time heals or fells it");
            }
            let target = super::super::Target::build(head, true, GATE);
            let unit = world.unit_mut(by);
            unit.goal = super::super::Goal { target, player: true, attempts: 0 };
            unit.timer_milliseconds = 1;
            world.build_tick(by, head);
            let raised = world.unit(head).unwrap();
            assert!(raised.hit_points > 0 && raised.sunk == 0, "a later step raises it again");
        });
    }

    /// A builder that worked through a gate's end part stays counted on the gate once its goal
    /// ends: the first action raises the head's count (0060d7a5) and the goal's destructor
    /// (0060bc04) lowers the part's. One that names the head is counted off, and so is one whose
    /// repair is finished (0060bd19). A goal pointed at another part (0060c0f5) goes by the part
    /// it names last. The count sets the next repair's share: 160 points for one builder, 80
    /// with three left over (NeoEE's gates game 924, tick 7041).
    #[test]
    fn a_builder_of_a_gates_end_part_stays_counted() {
        let share = |fixture: &mut Fixture| fixture.classes[2].repair_rate = 1.6;
        with_gate_world(SCRIPT, share, |world| {
            let parts = gate_at(world, 1, (6, 5));
            let (end, head) = (parts[0], parts[2]);
            let at = world.index_of(head).unwrap();
            assert_eq!(world.chain_head(world.index_of(end).unwrap()), at);
            let citizen = world.spawn(1, 2, 3.5, 3.5, None).unwrap();
            let by = world.index_of(citizen).unwrap();
            let start = |world: &mut World<'_>, site| {
                let target = super::super::Target::build(site, true, GATE);
                world.unit_mut(by).goal = super::super::Goal { target, player: true, attempts: 0 };
                let before = world.count_builder(by);
                assert!(!before.counted && world.count_builder(by).counted, "counted once");
            };
            let leave = |world: &mut World<'_>| {
                world.unit_mut(by).goal = super::super::Goal::default();
                world.builders_counted(head)
            };
            world.unit_mut(at).hit_points = 1;
            start(world, head);
            assert_eq!((world.builders_counted(end), leave(world)), (1, 0), "the head's");
            for left in 1..=3 {
                start(world, end);
                assert_eq!((world.builders_counted(head), leave(world)), (left, left));
            }
            let alone = world.kind(1, GATE).hit_points;
            start(world, end);
            assert_eq!(world.builders_counted(head), 4, "three left and one at work");
            // 1.6 hundredths of the gate's hit points, rounded up, then half of it, rounded up.
            let expected = (alone * 16).div_ceil(1000).div_ceil(2);
            assert_eq!(world.repair_step(at, by, false), expected, "3 / (4 + 2) of a step");
            world.builder_moved(at, Some(end), parts[4]);
            assert_eq!(world.builders_counted(head), 4, "another end part");
            world.builder_moved(at, Some(parts[4]), head);
            let super::super::Target::Build { ref mut site, .. } = world.unit_mut(by).goal.target
            else {
                panic!("a build goal")
            };
            *site = head;
            assert_eq!((world.builders_counted(end), leave(world)), (4, 3), "the head last");
            start(world, end);
            world.unit_mut(at).hit_points = alone;
            assert!(world.finish_site(by, end), "whole again");
            assert_eq!((world.builders_counted(end), leave(world)), (3, 3), "finished");
        });
    }

    /// A gate's work tiles (class slot 17, `EEUCGate::GetSurroundingTiles` 00602877): closed,
    /// the rings of all five parts, each tile once, by rising y and falling x; open, the rings of
    /// its two posts alone.
    #[test]
    fn a_gate_is_worked_round_its_whole_chain() {
        with_gate(|world| {
            let parts = gate_at(world, 1, (6, 5));
            let mut ring = super::super::places::Ring::new();
            world.surrounding_tiles(&world.unit(parts[0]).unwrap().clone(), &mut ring);
            let row = |y: i32| (3..=9).rev().map(move |x| (x, y));
            let all: vec::Vec<_> = (4..=6).flat_map(row).collect();
            assert_eq!(ring.tiles(), all, "three rows of seven, the parts' own tiles too");
            let head = world.index_of(parts[2]).unwrap();
            world.unit_mut(head).action = gate::OPEN;
            world.surrounding_tiles(&world.unit(parts[2]).unwrap().clone(), &mut ring);
            let posts: vec::Vec<_> = (0u32..)
                .zip(world.units())
                .filter(|(at, u)| parts.contains(&u.id) && world.gate_post(*at))
                .map(|(_, u)| u.tile())
                .collect();
            assert_eq!(posts.len(), 2, "two posts");
            assert!(ring.count < 21, "the doorway's rings left out");
            for &(x, y) in ring.tiles() {
                let near =
                    |p: &(u32, u32)| (p.0 as i32 - x).abs() <= 1 && (p.1 as i32 - y).abs() <= 1;
                assert!(posts.iter().any(near), "beside a post");
            }
        });
    }

    /// A gate starts closed; an enemy soldier beside it does not open it, its owner's soldier
    /// does, in five updates, and it closes again once the soldier walks off. The head opens
    /// and the posts follow it; the doors either side of the head take its action in the same
    /// tick (`EEUCGate::EnterAction` 006031b9), so all three let units through, and the posts
    /// stay Idle. An enemy in the GateOpeners set opens it too.
    #[test]
    fn gates_open_for_friends_and_gate_openers() {
        with_gate(|world| {
            world.set_war(1, 2, true);
            world.set_war(2, 1, true);
            let parts = gate_at(world, 1, (6, 5));
            let gate = parts[2];
            assert_eq!(world.unit(gate).unwrap().action, gate::CLOSED, "starts closed");
            let enemy = world.spawn(2, 1, 6.5, 6.5, None).unwrap();
            for _ in 0..10 {
                world.step();
            }
            assert_eq!(world.unit(gate).unwrap().action, gate::CLOSED, "not for an enemy");
            world.order_move(2, enemy, (2, 10));
            for _ in 0..60 {
                world.step();
            }
            let friend = world.spawn(1, 1, 6.5, 6.5, None).unwrap();
            let idle = world.unit(parts[0]).unwrap().action;
            let together = |world: &World<'_>| {
                let actions = parts.map(|p| world.unit(p).unwrap().action);
                assert_eq!([actions[1], actions[3]], [actions[2]; 2], "the doors as the head");
                assert_eq!([actions[0], actions[4]], [idle; 2], "the posts as they were");
            };
            let mut opened_at = None;
            for tick in 0..10 {
                world.step();
                together(world);
                if opened_at.is_none() && world.unit(gate).unwrap().action == gate::OPEN {
                    opened_at = Some(tick);
                }
            }
            let open: [f32; 5] = core::array::from_fn(|p| world.unit(parts[p]).unwrap().gate_open);
            assert_eq!(open, [OPEN, 0.0, OPEN, 0.0, OPEN], "the head and posts");
            assert!(opened_at.is_some_and(|t| t >= 5), "five updates to open: {opened_at:?}");
            world.order_move(1, friend, (10, 10));
            for _ in 0..60 {
                world.step();
                together(world);
            }
            let closed = *world.unit(gate).unwrap();
            assert_eq!((closed.action, closed.gate_open), (gate::CLOSED, 0.0), "closed again");
            let horse = world.spawn(2, 2, 6.5, 6.4, None).unwrap();
            for _ in 0..10 {
                world.step();
            }
            assert!(world.unit(horse).unwrap().alive);
            assert_eq!(world.unit(gate).unwrap().action, gate::OPEN, "a gate opener opens it");
        });
    }

    /// A friend opens a gate only when it walks (`class+0x5d4` bit 1, 00602fe1): a helicopter
    /// of the owner's over the gate, or a ship, leaves it shut.
    #[test]
    fn a_gate_stays_shut_under_its_owners_helicopter() {
        for (unit_class, opens) in [(5, true), (7, false), (9, false), (3, false)] {
            let adjust = |fixture: &mut Fixture| fixture.classes[1].unit_class = unit_class;
            with_gate_world(SCRIPT, adjust, |world| {
                let parts = gate_at(world, 1, (6, 5));
                let head = world.index_of(parts[2]).unwrap();
                world.spawn(1, 1, 6.5, 6.5, None).unwrap();
                let near = world.gate_condition(head, UNIT_IN_OPENING_RANGE);
                assert_eq!(near, Some(opens), "unit class {unit_class}");
            });
        }
    }

    /// A gate's update follows its transitions (`TickUnit_00547e0e` runs `FUN_005f0f7e` before
    /// the class's update, `EEUCGate::UpdateUnit` 00603790): the tick its owner's soldier makes
    /// it enter Opening, its head is already a fifth open.
    #[test]
    fn a_gate_opens_a_fifth_in_the_tick_it_enters_opening() {
        with_gate(|world| {
            let parts = gate_at(world, 1, (6, 5));
            let gate = parts[2];
            world.spawn(1, 1, 6.5, 6.5, None).unwrap();
            let mut entered = None;
            for _ in 0..20 {
                world.step();
                let head = *world.unit(gate).unwrap();
                if head.action == gate::OPENING {
                    entered = Some(head.gate_open);
                    break;
                }
            }
            assert_eq!(entered, Some(0.2), "a fifth open as it enters Opening");
        });
    }

    /// A gate opens in five updates and closes in six: 0.2 is stored as a little more than a
    /// fifth, and each difference is rounded to an `f32` (`fsub [0x831678]`, 00603800, then
    /// `fstp` 00603829), so five from 1.0 leave 2^-25 (0x33000000), which IsClosed (00603634,
    /// an exact compare with 0.0) refuses. The expected bits follow from those instructions.
    #[test]
    fn a_gate_opens_in_five_updates_and_closes_in_six() {
        with_gate(|world| {
            let gate = gate_at(world, 1, (6, 5))[2];
            let head = world.index_of(gate).unwrap();
            let run = |world: &mut World<'_>, action, updates: u32| {
                world.unit_mut(head).action = action;
                (0..updates).for_each(|_| world.gate_work(head));
                world.unit(gate).unwrap().gate_open.to_bits()
            };
            assert!(run(world, gate::OPENING, 4) < OPEN.to_bits(), "not in four");
            assert_eq!(run(world, gate::OPENING, 1), OPEN.to_bits(), "open in five");
            assert_eq!(run(world, gate::CLOSING, 5), 0x3300_0000, "2^-25 left after five");
            assert_eq!(world.gate_condition(head, IS_CLOSED), Some(false), "not shut yet");
            assert_eq!(run(world, gate::CLOSING, 1), 0, "shut by the sixth");
            assert_eq!(world.gate_condition(head, IS_CLOSED), Some(true), "shut");
        });
    }

    /// A save before version 290 kept a gate's opening in fifths: its byte loads as the float
    /// the original's sums give on the way up (0.2 added and stored each time).
    #[test]
    fn an_older_saves_fifths_are_the_sums() {
        let mut sum = 0.0f32;
        for fifths in 0..=5u8 {
            assert_eq!((f32::from(fifths) / 5.0).to_bits(), sum.to_bits(), "{fifths} fifths");
            sum = (X87::load(sum) + OPEN_STEP).store().min(OPEN);
        }
        assert_eq!(sum.to_bits(), OPEN.to_bits(), "open");
    }

    /// A gate's door sounds (`dbsounds` 0x1e1, `EEUCGate::EnterAction` 006031b9) as its parts
    /// enter Opening and again as they enter Closing, at the gate's own place, and not while
    /// it stands closed or open.
    #[test]
    fn a_gate_sounds_as_it_opens_and_closes() {
        with_gate(|world| {
            let parts = gate_at(world, 1, (6, 5));
            let doors = |world: &World<'_>| {
                world.noises().since(0).filter(|n| n.record == crate::noises::GATE).count()
            };
            for _ in 0..5 {
                world.step();
            }
            assert_eq!(doors(world), 0, "a closed gate is silent");
            let friend = world.spawn(1, 1, 6.5, 6.5, None).unwrap();
            for _ in 0..10 {
                world.step();
            }
            assert_eq!(world.unit(parts[2]).unwrap().action, gate::OPEN);
            let opened = doors(world);
            assert!(opened >= 1, "opening sounds: {opened}");
            let head = world.unit(parts[2]).unwrap();
            let heard = world.noises().since(0).find(|n| n.record == crate::noises::GATE);
            assert!(heard.is_some_and(|n| (n.at().1 - head.y).abs() < 2.0), "at the gate");
            for _ in 0..5 {
                world.step();
            }
            assert_eq!(doors(world), opened, "an open gate is silent");
            world.order_move(1, friend, (10, 10));
            for _ in 0..60 {
                world.step();
            }
            assert_eq!(world.unit(parts[2]).unwrap().action, gate::CLOSED);
            assert!(doors(world) > opened, "closing sounds: {}", doors(world));
        });
    }

    /// A locked gate stays closed for its owner's soldier but still opens for an enemy gate
    /// opener; unlocked, it opens for the soldier again.
    #[test]
    fn a_locked_gate_opens_only_for_gate_openers() {
        with_gate(|world| {
            world.set_war(1, 2, true);
            world.set_war(2, 1, true);
            let gate = gate_at(world, 1, (6, 5))[2];
            world.order_lock(1, gate, true);
            let friend = world.spawn(1, 1, 6.5, 6.5, None).unwrap();
            for _ in 0..10 {
                world.step();
            }
            assert_eq!(world.unit(gate).unwrap().action, gate::CLOSED, "locked against friends");
            let horse = world.spawn(2, 2, 6.5, 6.4, None).unwrap();
            for _ in 0..10 {
                world.step();
            }
            assert_eq!(world.unit(gate).unwrap().action, gate::OPEN, "a gate opener opens it");
            world.order_move(2, horse, (1, 1));
            world.order_lock(1, gate, false);
            for _ in 0..10 {
                world.step();
            }
            assert!(world.unit(friend).unwrap().alive);
            assert_eq!(world.unit(gate).unwrap().action, gate::OPEN, "open for the friend");
        });
    }

    /// A gate saved half open loads into a fresh world with the same checksum, its chain's
    /// links included, and both go on alike.
    #[test]
    fn a_half_open_gate_survives_a_save() {
        with_gate(|played| {
            let parts = gate_at(played, 1, (6, 5));
            let gate = parts[2];
            let fighter = played.spawn(1, 1, 6.5, 6.5, None).unwrap();
            // A locked fighter: the flag is saved and checksummed whatever unit carries it.
            let unlocked = played.checksum();
            played.order_lock(1, fighter, true);
            assert_ne!(played.checksum(), unlocked, "the lock is checksummed");
            for _ in 0..3 {
                played.step();
            }
            let open = played.unit(gate).unwrap().gate_open;
            assert!(open > 0.0 && open < OPEN, "half open: {open}");
            let mut bytes = vec![0u8; 1 << 20];
            let length = crate::save::save(played, &mut bytes).unwrap() as usize;
            with_gate(|loaded| {
                crate::save::load(loaded, &bytes[..length]).unwrap();
                assert_eq!(loaded.unit(gate).unwrap().gate_open, open);
                assert_eq!(loaded.unit(gate).unwrap().next, parts[1], "the links are saved");
                assert!(loaded.unit(fighter).unwrap().locked, "the lock is saved");
                for _ in 0..8 {
                    crate::digest::assert_alike(loaded, played);
                    played.step();
                    loaded.step();
                }
                assert_eq!(loaded.unit(gate).unwrap().action, gate::OPEN);
            });
        });
    }
}
