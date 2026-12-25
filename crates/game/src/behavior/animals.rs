//! The herd animals' own conditions and actions in their scripts (`land animal.tai`,
//! `notes/herds.md` 6): whether a member is a calf or grown and what its kind does when hurt
//! (conditions 19004 to 19008, `EEUnitClass::virtual_39` 0061b677), and the two actions an
//! attacked member enters, AnimalRetaliation (2022, `FUN_0049ca4a`) and AnimalParentalVengance
//! (2023, `FUN_0049dee8`).

use super::{Target, action};
use crate::herds::{Animal, GROWN};
use crate::units::Unit;
use crate::world::World;

const IS_BABY: u16 = 19004;
const IS_ADULT: u16 = 19005;
const HAS_GROUP_ATTACK: u16 = 19006;
const HAS_GROUP_FLEE: u16 = 19007;
const HAS_PARENTAL_VENGEANCE: u16 = 19008;
/// The actions (`EnterAction` 0061ad41, cases 0x7e6 and 0x7e7).
pub const ANIMAL_RETALIATION: u16 = 2022;
pub const ANIMAL_PARENTAL_VENGEANCE: u16 = 2023;
/// The chance a stalking kind's member runs rather than turns on its attacker
/// (`DAT_008257b0`, read from the user's `Empire Earth.exe`).
const FLEES_BELOW: f32 = 0.75;

const _: () = assert!(IS_BABY < HAS_PARENTAL_VENGEANCE, "the herd conditions' range");
const _: () = assert!(FLEES_BELOW > 0.0 && FLEES_BELOW < 1.0, "a chance");

impl World<'_> {
    /// The size factor of `unit` (`+0x240`): its herd member's, or its own while it waits to
    /// join one; 1 for every other unit.
    fn size_factor(&self, unit: &Unit) -> f32 {
        let herds = self.herds();
        let member = self.herd_of(unit.id).and_then(|h| {
            let herd = &herds.all()[h];
            herd.position(unit.id).map(|p| herd.members()[p].size)
        });
        let waiting = herds.pending().iter().find(|j| j.id == unit.id).map(|j| j.size);
        let size = member.or(waiting).unwrap_or(GROWN);
        assert!(size > 0.0 && size <= GROWN, "a size factor");
        assert!(size.is_finite(), "a size factor");
        size
    }

    /// The animal record of the herd `unit` belongs to (`+0x200`, then the herd's `+0xa4`).
    fn herd_record(&self, unit: &Unit) -> Option<Animal> {
        let herd = self.herd_of(unit.id)?;
        let kind = self.herds().all()[herd].kind;
        let record = self.animals.of_index(kind).copied();
        assert!(record.is_none_or(|r| r.index == i32::from(kind)), "the herd's own kind");
        record
    }

    /// The herd conditions (`EEUnitClass::virtual_39` 0061b677): IsBaby (19004) and IsAdult
    /// (19005) compare the size factor with 1; HasGroupAttack (19006) and HasGroupFlee (19007)
    /// read the herd's record, false for a unit in no herd; HasParentalVengance (19008) also
    /// needs the unit's class to deal damage (`class+0x510` at least 1, the port's attack
    /// above 0). `None` for any other condition.
    pub(super) fn herd_condition(&self, unit: &Unit, id: u16) -> Option<bool> {
        if !(IS_BABY..=HAS_PARENTAL_VENGEANCE).contains(&id) {
            return None;
        }
        let record = self.herd_record(unit);
        let holds = match id {
            IS_BABY => self.size_factor(unit) < GROWN,
            IS_ADULT => self.size_factor(unit) >= GROWN,
            HAS_GROUP_ATTACK => record.is_some_and(|r| r.group_attack),
            HAS_GROUP_FLEE => record.is_some_and(|r| r.group_flee),
            _ => record.is_some_and(|r| r.parental_vengeance) && self.class_of(unit).attack > 0.0,
        };
        assert!((IS_BABY..=HAS_PARENTAL_VENGEANCE).contains(&id), "a herd condition");
        assert!(id != HAS_GROUP_FLEE || !holds || record.is_some(), "a record answered");
        Some(holds)
    }

    /// The herd actions' entries; `None` for any other action, else the action to switch to.
    pub(super) fn herd_entry(&mut self, index: u32, entered: u16) -> Option<Option<u16>> {
        let next = match entered {
            ANIMAL_RETALIATION => self.animal_retaliation(index),
            ANIMAL_PARENTAL_VENGEANCE => {
                self.parental_vengeance(index);
                None
            }
            _ => return None,
        };
        assert!(entered == ANIMAL_RETALIATION || next.is_none(), "vengeance enters for itself");
        assert!(next.is_none_or(|n| n != 0), "a real action");
        Some(next)
    }

    /// Whether `unit` may turn on its recorded attacker (`u+0x1dc`, `FUN_0049ca4a`): the
    /// attacker is still in the table, the unit's class deals damage (`class+0x510` above 0),
    /// the attacker's class can be damaged ([`World::damageable`]), and the family table
    /// as read (`DAT_008d200c`, no handicap) is above 0 at the attacker's family (`+0x4c4`)
    /// and the unit's ammunition (`+0x4c8`). Returns the attacker's id.
    fn avenges(&self, unit: &Unit) -> Option<u32> {
        let attacker = unit.attacker.and_then(|a| self.body_named(a))?;
        let mine = self.rules.classes[usize::from(unit.class)];
        let family = self.rules.classes[usize::from(attacker.class)].family;
        let fraction = self.rules.combat.family_fraction(
            family,
            mine.ammo_type,
            crate::combat::Handicap::None,
        );
        let can_be_hurt = self.damageable(attacker.class);
        let hurts = self.class_of(unit).attack > 0.0 && can_be_hurt && fraction > 0.0;
        assert!(attacker.id != unit.id, "nobody attacks itself");
        assert!(unit.attacker.is_some(), "a recorded attacker");
        hurts.then_some(attacker.id)
    }

    /// `FUN_0049cb32`: each of `members` from the last takes an attack goal on `target` and
    /// enters InitialAttackState (`IssueUnitGoalAndAction_0049de9d`).
    pub(crate) fn herd_attacks(&mut self, members: &[u32], target: u32) {
        let Some(prey) = self.body_named(target) else { return };
        let tile = self.attack_tile(&prey);
        for &member in members.iter().rev() {
            let Some(at) = self.index_of(member) else { continue };
            let goal = Target::Unit { id: target, tile };
            let _ = self.issue_herd_goal(at, goal, action::INITIAL_ATTACK_STATE);
        }
        assert!(members.len() <= crate::herds::MEMBERS_MAX, "a herd at most");
        assert_eq!(prey.id, target, "the prey");
    }

    /// AnimalRetaliation's entry (`FUN_0049ca4a`, for a unit in a herd): a kind that does not
    /// stalk herds always runs, and a stalker runs when a drawn fraction is under
    /// [`FLEES_BELOW`] (FleeDanger, class slot 16); otherwise it turns alone on its attacker
    /// when it can ([`World::avenges`]). The recorded attacker is forgotten either way.
    fn animal_retaliation(&mut self, index: u32) -> Option<u16> {
        let unit = self.units()[crate::map::index(index)];
        let record = self.herd_record(&unit)?;
        let next = if !record.hunts_herds || self.random_quotient() < FLEES_BELOW {
            Some(self.flee_danger(index))
        } else {
            if let Some(attacker) = self.avenges(&unit) {
                self.herd_attacks(&[unit.id], attacker);
            }
            None
        };
        self.unit_mut(index).attacker = None;
        assert!(self.units()[crate::map::index(index)].attacker.is_none(), "forgotten");
        assert!(next.is_none_or(|n| n == action::IDLE || n == action::PREPARE_TO_MOVE));
        next
    }

    /// AnimalParentalVengance's entry (`FUN_0049dee8(unit, 1)`): when the unit can turn on its
    /// attacker, its whole herd attacks it, the members from the last. The recorded attacker
    /// stays.
    fn parental_vengeance(&mut self, index: u32) {
        let unit = self.units()[crate::map::index(index)];
        let Some(attacker) = self.avenges(&unit) else { return };
        let Some(herd) = self.herd_of(unit.id) else { return };
        let mut members = [0u32; crate::herds::MEMBERS_MAX];
        let all = self.herds().all()[herd].members();
        for (slot, member) in members.iter_mut().zip(all) {
            *slot = member.id;
        }
        let count = all.len();
        self.herd_attacks(&members[..count], attacker);
        assert!(count <= crate::herds::MEMBERS_MAX, "a herd at most");
        assert!(count > 0, "the unit's own herd");
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use crate::herds::{Animal, HERDS_MAX, Herd};
    use crate::world::World;
    use crate::world::tests::Fixture;

    use super::*;

    /// The wolf's class, family 17, added to the fixture's as object 5.
    const WOLF: u16 = 5;

    fn with_wolves(stalks: bool, body: impl FnOnce(&mut World<'_>, [u32; 2])) {
        let mut fixture = Fixture::new();
        let mut class = fixture.classes[1];
        class.family = 0x11;
        fixture.classes.push(class);
        let mut storage = std::vec![Herd::EMPTY; HERDS_MAX];
        let records = [Animal {
            object: i32::from(WOLF),
            size_minimum: 4,
            size_maximum: 4,
            roam_maximum: 2,
            newborn_size: 0.4,
            hunts_herds: stalks,
            group_attack: true,
            ..Animal::default()
        }];
        let mut world = fixture.world(3);
        world.set_animals(&records, &mut storage);
        let ids = [(3.5, 3.5), (4.5, 3.5)].map(|(x, y)| world.spawn(0, WOLF, x, y, None).unwrap());
        world.assign_herds(0);
        body(&mut world, ids);
    }

    /// The two herd actions are scriptable, so a unit whose script uses them (`land
    /// animal.tai`, `land animal no attack.tai`) follows it rather than running unscripted.
    #[test]
    fn the_herd_actions_are_scriptable() {
        assert!(super::super::scriptable_action(ANIMAL_RETALIATION), "AnimalRetaliation");
        assert!(super::super::scriptable_action(ANIMAL_PARENTAL_VENGEANCE), "the vengeance");
    }

    /// IsBaby and IsAdult read the member's size factor; HasGroupAttack and HasGroupFlee the
    /// herd's record; a unit in no herd answers false to both.
    #[test]
    fn the_herd_conditions_read_the_member_and_its_record() {
        with_wolves(true, |world, [grown, calf]| {
            let herd = &mut world.herds.herds[0];
            let at = herd.position(calf).unwrap();
            herd.members[at].size = 0.4;
            let unit = |world: &World<'_>, id| *world.unit(id).unwrap();
            let (grown, calf) = (unit(world, grown), unit(world, calf));
            assert_eq!(world.herd_condition(&calf, IS_BABY), Some(true));
            assert_eq!(world.herd_condition(&calf, IS_ADULT), Some(false));
            assert_eq!(world.herd_condition(&grown, IS_ADULT), Some(true));
            assert_eq!(world.herd_condition(&grown, HAS_GROUP_ATTACK), Some(true));
            assert_eq!(world.herd_condition(&grown, HAS_GROUP_FLEE), Some(false));
            assert_eq!(world.herd_condition(&grown, 2041), None, "not a herd condition");
            let stray = world.spawn(1, 1, 8.5, 8.5, None).unwrap();
            let stray = unit(world, stray);
            assert_eq!(world.herd_condition(&stray, HAS_GROUP_ATTACK), Some(false), "no herd");
        });
    }

    /// AnimalRetaliation draws its chance only for a kind that stalks herds, and forgets the
    /// recorded attacker either way.
    #[test]
    fn only_a_stalker_draws_on_retaliation() {
        for stalks in [false, true] {
            with_wolves(stalks, |world, [wolf, _]| {
                let index = world.index_of(wolf).unwrap();
                world.unit_mut(index).attacker = Some(12_345);
                let before = world.random_state();
                let _ = world.animal_retaliation(index);
                let mut expected = rts_engine::random::Random::with_state(before);
                if stalks {
                    let _ = expected.generate();
                }
                assert_eq!(world.random_state(), expected.state(), "stalks: {stalks}");
                assert_eq!(world.units()[index as usize].attacker, None, "forgotten");
            });
        }
    }

    /// A wolf turns on an attacker its class can hurt (`FUN_0049ca4a`): attack above 0, the
    /// attacker's class with a combat type, and the family table above 0; an attacker whose
    /// class takes no damage (no combat type) is let be.
    #[test]
    fn a_wolf_avenges_only_an_attacker_it_can_hurt() {
        let mut fixture = Fixture::new();
        let mut wolf = fixture.classes[1];
        (wolf.family, wolf.attack) = (0x11, 5.0);
        let ghost = crate::classes::Class { combat_type: None, ..fixture.classes[1] };
        fixture.classes.push(wolf);
        fixture.classes.push(ghost);
        assert!(fixture.classes[1].combat_type.is_some(), "the fixture's class takes damage");
        let mut world = fixture.world(3);
        let wolf = world.spawn(0, WOLF, 3.5, 3.5, None).unwrap();
        let soldier = world.spawn(1, 1, 5.5, 3.5, None).unwrap();
        let ghost = world.spawn(1, WOLF + 1, 6.5, 3.5, None).unwrap();
        let index = world.index_of(wolf).unwrap();
        world.unit_mut(index).attacker = Some(soldier);
        let unit = world.units()[index as usize];
        assert_eq!(world.avenges(&unit), Some(soldier), "the even table lets it");
        world.unit_mut(index).attacker = Some(ghost);
        let unit = world.units()[index as usize];
        assert_eq!(world.avenges(&unit), None, "an attacker that takes no damage");
    }
}
