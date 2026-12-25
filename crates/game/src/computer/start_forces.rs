//! The defence commander's three start forces in a deathmatch
//! (`EECPDefenseCommander::DeathmatchStartForces` 00474a6f, called by the first think 0043f91a
//! after the building counts), read in the decompilation and the disassembly
//! (`notes/computer_players.md` 5.4.8).
//!
//! Each draws one land class the player's raids may use and, with room for defenders, a hostile
//! player, then makes a group of up to twenty of that class under an inactive task: its units
//! are trained and take a guard post.

use super::military::favorite_open;
use super::selector::Strategy;
use super::{Computer, Computers};
use crate::classes::CLASS_COUNT_MAX;
use crate::world::World;

/// How many forces the first think makes (0043f91a counts down from 3).
pub(super) const FORCES: u32 = 3;
/// The most units a force asks for (00474bd2).
const SIZE_MAX: u32 = 20;
/// The land units' unit class (`+0x4b4`), and the mines' family, which the screen refuses.
const LAND_CLASS: i32 = 5;
const MINE_FAMILY: i32 = 0x16;
/// The unit kinds the screen refuses (004744e4 to 0047450a).
const NEVER_KINDS: [i32; 7] = [3, 10, 13, 16, 20, 28, 30];
/// The action a class's script must have (`GetActionEntry_00622017(0x7e0)`, AttackEnemyUnit).
const ATTACK_ENEMY_UNIT: u16 = 2016;
const _: () = assert!(FORCES > 0 && SIZE_MAX > 0);

/// Whether the screen at 0082796c accepts `id` (slot 1, 004743c6, disassembled): a class of the
/// player's epoch or before, that moves, for the AI's raids (`+0x616`), whose tech and first
/// producer are open ([`favorite_open`]); a land unit of no mine's family, casting no power, no
/// healer (`+0x624`), whose script attacks (asked only where scripts are loaded **[port]**), and
/// of none of seven unit kinds. A land unit is never a projectile (`+0x620`). Kind 0 has no list
/// in `ScreenUnitClasses` (00430205).
fn accepts(world: &World<'_>, player: u8, id: u16) -> bool {
    let Some(class) = world.class(id).filter(|c| c.present && c.unit_kind > 0) else {
        return false;
    };
    let Some(tech) = crate::techs::find(world.rules.techs, class.tech_id) else { return false };
    let fits = tech.epoch <= world.player_state(player).epoch
        && class.maximum_velocity != 0.0
        && class.ai_raid_use
        && class.unit_class == LAND_CLASS
        && class.family != MINE_FAMILY
        && !class.casts_powers
        && !world.rules.catalog.in_set(crate::behavior::healers::HEALERS, id)
        && !NEVER_KINDS.contains(&class.unit_kind)
        && world.class_table(id).is_none_or(|t| t.action(ATTACK_ENEMY_UNIT).is_some());
    let accepted = fits && favorite_open(world, player, tech);
    assert!(!accepted || class.unit_kind > 0, "of a kind");
    assert!(!accepted || class.unit_class == LAND_CLASS, "a land unit");
    accepted
}

/// The classes the screen accepts as 00474a6f lists them: the unit kinds ascending, each kind's
/// in id order. Returns how many.
fn listed(world: &World<'_>, player: u8, list: &mut [u16; CLASS_COUNT_MAX]) -> usize {
    let mut count = 0usize;
    for index in 0..world.rules.classes.len().min(CLASS_COUNT_MAX) {
        let id = u16::try_from(index).expect("under CLASS_COUNT_MAX");
        if accepts(world, player, id) {
            list[count] = id;
            count += 1;
        }
    }
    let kind = |id: &u16| world.rules.classes[usize::from(*id)].unit_kind;
    list[..count].sort_unstable_by_key(|id| (kind(id), *id));
    assert!(count <= world.rules.classes.len(), "of the rules' classes");
    assert!(list[..count].is_sorted_by_key(kind), "the kinds ascending");
    count
}

impl Computers<'_> {
    /// One start force (00474a6f): a class drawn from the list, then, with room for defenders
    /// (`ComputeDefenseRoom` 00475fe1) after that draw, a hostile player, and a group of
    /// `min(room, 20)` of the class from a strategy of mission kind 5 and one criterion of kind 3
    /// (`Strategy::of_class`), its task the constructor's (inactive) naming the player. The screen
    /// accepts nothing where the player's least number of military buildings is 0 (`+0xddc`,
    /// `+0xde4` or `+0xdec` by difficulty). Returns the group's slot.
    ///
    /// With nobody hostile the task names the world's player (`DAT_00918374`), and the group is
    /// made against it as against any other.
    pub(super) fn start_force(
        &self,
        computer: &mut Computer,
        world: &mut World<'_>,
    ) -> Option<usize> {
        assert!(self.deathmatch, "only a deathmatch starts with forces");
        let player = computer.player;
        // Slot 31 answers 0 until the target's first pass, which comes after these forces, so
        // the original works the target out here (00474ae6 to 00474af0), leaving its timer.
        if world.population_cap(player) == Some(0) {
            let target = self.population_target(world, player);
            world.set_population_target(player, target);
        }
        let mut list = [0u16; CLASS_COUNT_MAX];
        // The class test's end reads attribute 106 for 0, 1 or 2 and takes no class for any other
        // difficulty, a trigger's (00474534 to 0047450c).
        let none = self.military_minimum() == 0 || self.difficulty == super::Difficulty::Other;
        let count = if none { 0 } else { listed(world, player, &mut list) };
        if count == 0 {
            return None;
        }
        let drawn = world.random_below(u32::try_from(count).expect("bounded"));
        let class = list[usize::try_from(drawn).expect("a place in the list")];
        let size = self.room(computer, world).min(SIZE_MAX);
        if size == 0 {
            return None;
        }
        // With nobody hostile the pick names the world's player (`DAT_00918374`).
        let enemy = super::defense::random_hostile(world, player);
        let task = super::epoch_attack::constructed(computer, enemy);
        let strategy = Strategy::of_class(class, size);
        let made = self.create_group_from_strategy(computer, world, task, strategy);
        assert!(made.is_none_or(|slot| slot < super::groups::GROUPS_MAX), "a slot");
        made
    }
}

#[cfg(test)]
mod tests {
    use super::{CLASS_COUNT_MAX, listed};
    use crate::computer::groups::{Mission, POST_AREA};
    use crate::computer::intelligence::LAND;
    use crate::computer::{ATTRIBUTE_COUNT, Attribute, Computers, Difficulty, Roster};
    use crate::world::tests::Fixture;

    /// The list walks the kinds ascending and each kind's classes by id; a class no raid uses,
    /// one of a refused kind and one of kind 0 stay out.
    #[test]
    fn the_classes_are_listed_by_kind() {
        let mut fixture = fixture();
        let land = fixture.classes[1];
        for (kind, raids) in [(1, true), (2, false), (13, true), (0, true), (2, true)] {
            let class = crate::classes::Class { unit_kind: kind, ai_raid_use: raids, ..land };
            fixture.classes.push(class);
        }
        let world = fixture.world(3);
        let mut list = [0u16; CLASS_COUNT_MAX];
        let count = listed(&world, 1, &mut list);
        let first = u16::try_from(world.rules.classes.len()).unwrap() - 5;
        assert_eq!(list[..count], [first, 1, first + 4], "kind 1, then 2's by id");
    }

    fn fixture() -> Fixture {
        let mut fixture = Fixture::sized(32);
        fixture.players = 3;
        let class = &mut fixture.classes[1];
        (class.unit_class, class.unit_kind, class.tech_id) = (5, 2, 9000);
        (class.ai_raid_use, class.maximum_velocity, class.population) = (true, 1.0, 1);
        (fixture.classes[4].unit_class, fixture.classes[4].maximum_velocity) = (2, 0.0);
        fixture
    }

    /// Three forces at a deathmatch's start, before the target's own first pass (00474af0 works
    /// it out, a deathmatch's own cap): with room for five defenders (attribute 20's
    /// quarter of the cap of 20), the first asks for five of the one class listed, posted to an
    /// area under no task and naming the one hostile player; a group with no units yet
    /// takes no room (0042d33c), so the next two ask for as many. With attribute 106's deathmatch minimum 0
    /// no class passes and nothing is drawn.
    #[test]
    fn a_deathmatch_starts_with_forces() {
        let mut attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        attributes[20] = Attribute { first: 0, second: 0, third: 0.25 };
        attributes[106] = Attribute { first: 1, second: 3, third: 0.0 };
        let mut fixture = fixture();
        let mut world = fixture.world(7);
        world.analyze_map();
        world.set_population_limit(40);
        world.set_war(1, 2, true);
        world.spawn(1, 4, 20.5, 32.5, None).unwrap();
        world.spawn(2, 4, 44.5, 32.5, None).unwrap();
        let roster = Roster { citizen: 2, town_center: 4, ..Roster::default() };
        let mut computers = Computers::new(&world, 1 << 1, &attributes, roster, Difficulty::Medium);
        computers.set_deathmatch(true);
        computers.start(&mut world); // the unit manager's records
        let mut computer = computers.computer(&world, 1);
        world.computer_state.constructed[1] =
            Some(crate::create_game::Constructed { look_ms: 0, replenish_ms: 0 });
        assert_eq!(world.population_cap(1), Some(0), "no target before the forces");
        let slot = computers.start_force(&mut computer, &mut world).expect("a force");
        assert_eq!(world.population_cap(1), Some(20), "worked out for the first force");
        let room = computers.room(&computer, &world);
        let group = world.groups.group(1, slot);
        assert_eq!((group.mission, group.enemy), (Some(Mission::Defend), 2), "a defence");
        let sub = world.groups.sub((1, slot, LAND));
        assert_eq!(sub.open_list(), &[1; 5][..], "five of the class");
        assert_eq!((sub.post, sub.active), (POST_AREA, false), "to guard, with no task");
        assert_eq!(room, 5, "a quarter of the cap");
        for _ in 1..super::FORCES {
            let slot = computers.start_force(&mut computer, &mut world).expect("another");
            assert_eq!(world.groups.view((1, slot, LAND)).open_list().len(), 5, "as many again");
        }
        attributes[106].second = 0;
        let mut computers = Computers::new(&world, 1 << 1, &attributes, roster, Difficulty::Medium);
        computers.set_deathmatch(true);
        let before = world.random_state();
        assert_eq!(computers.start_force(&mut computer, &mut world), None, "no class passes");
        assert_eq!(world.random_state(), before, "nothing drawn");
        // Nor with a trigger's difficulty, outside 0 to 2 (00474534).
        (attributes[106].second, attributes[106].third) = (3, 3.0);
        let mut computers = Computers::new(&world, 1 << 1, &attributes, roster, Difficulty::Other);
        computers.set_deathmatch(true);
        assert_eq!(computers.start_force(&mut computer, &mut world), None, "no class passes");
        assert_eq!(world.random_state(), before, "nothing drawn");
    }
}
