//! A group's unit improvements (`GatherUnits` 00456077's extra step, `FUN_0045720d`, read in the
//! decompilation and the disassembly of the user's `Empire Earth.exe`;
//! `notes/computer_players.md` 5.2.15).
//!
//! After the selection, when the game allows unit improvements (`DAT_00918e9b`, the world's
//! option `+0xb9b`), the combat manager's activity 8 (`+0x62`) is on and the difficulty is above
//! easy (`+0xba4`), the player buys improvements for the classes it chose:
//!
//! 1. The selection's classes, one entry a unit to train, in their order, then the class of
//!    each unit at hand, shuffled (`FUN_00440311`, the library's `random_shuffle`, as
//!    [`super::selector::shuffle`]). A class comes as often as it was chosen: the original
//!    looks each up before adding it (0044041c, at 004572c1 and 00457390), but in the still
//!    empty vector of stats (`ebp-0x38`) and not in the one of classes it adds to (`ebp-0x48`),
//!    so it finds none. A force of twenty of one class draws nineteen times, as NeoEE did.
//! 2. For each of the first attribute 46 of them (`+0xd84`, its first value), the stats 0 to 15
//!    it may buy now (`CanBuyUpgrade` 00555575 with no message: the level offered, within the
//!    points and the maximum, and its price at hand), shuffled.
//! 3. For the first attribute 47 of those (`+0xd80`), the `i`-th (from 0) is tried `i + 1`
//!    times: while it may still be bought it is paid (the player's slot 44, 0055bf4a: the next
//!    level's price, through the civilization's adjustment) and applied at once
//!    (`FUN_0055c0e0(class, stat, 0)`, one level up), without the queue or its time.
//!
//! The port's stats are those it raises (`upgrades::ported`), and a full queue refuses a level
//! (`World::improvable`); a stat it does not raise is never listed **[port]**.

use super::selector::{Selection, shuffle};
use super::{Computer, Computers, Difficulty};
use crate::world::{STOCKPILE_SLOTS, World};

/// The stats a class may be improved in (`0x10`).
const STATS: u8 = 16;
/// Activity 8, the combat manager's `+0x62`.
const ACTIVITY: u8 = 8;
/// The most units a selection lists here: past any player's room, whose population the lobby
/// holds under it.
const LISTED_MAX: usize = 2048;
const _: () = assert!(STATS as usize == crate::upgrades::STATS, "the sixteen stats");

/// The price of `class`'s next level of `stat` for `player`, as slot 44 asks it (the level from
/// `FUN_00556b41`: those bought and queued, plus one).
fn price(world: &World<'_>, player: u8, class: u16, stat: u8) -> [i32; STOCKPILE_SLOTS] {
    let level = World::next_level(world.kind(player, class), stat);
    let price = world.upgrade_price(player, class, stat, level);
    assert!(level >= 1, "levels start at 1");
    assert!(price.iter().all(|p| *p >= 0), "prices are never negative");
    price
}

/// Whether `player` may buy the next level of `stat` for `class` now (`CanBuyUpgrade` 00555575):
/// the level offered and within the points and the maximum, and its adjusted price at hand.
fn buyable(world: &World<'_>, player: u8, class: u16, stat: u8) -> bool {
    if !world.improvable(player, class, stat) {
        return false;
    }
    let adjusted = world.adjusted(player, &price(world, player, class, stat));
    let stockpile = world.player(player).map_or([0; STOCKPILE_SLOTS], |p| p.stockpile);
    let affords = stockpile.iter().zip(&adjusted).all(|(have, cost)| have >= cost);
    assert!(usize::from(stat) < crate::upgrades::STATS, "a stat");
    assert!(adjusted.iter().all(|p| *p >= 0), "never negative");
    affords
}

impl Computers<'_> {
    /// `FUN_0045720d` for `selection`, when its gate holds (see the module's notes). Returns how
    /// many levels were bought.
    pub(super) fn improve_selected(
        &self,
        computer: &Computer,
        world: &mut World<'_>,
        selection: &Selection,
    ) -> u32 {
        let player = computer.player;
        let allowed = world.options.unit_improvements != 0
            && Self::on(computer, ACTIVITY)
            && self.difficulty != Difficulty::Easy;
        if !allowed {
            return 0;
        }
        let mut classes = [0u16; LISTED_MAX];
        let mut count = 0usize;
        for &(class, units) in &selection.classes[..selection.count] {
            let end = count.saturating_add(crate::map::index(units));
            assert!(end <= LISTED_MAX, "the units to improve are full: {end}, {LISTED_MAX} fit");
            classes[count..end].fill(class);
            count = end;
        }
        // Then the units at hand's, reused or given (the second walk, over `+0x14`).
        for class in selection.units.all().iter().filter_map(|id| world.unit(*id)).map(|u| u.class)
        {
            crate::room::push("units to improve", &mut classes, &mut count, class);
        }
        shuffle(world, &mut classes[..count]);
        let first =
            |attribute: usize| usize::try_from(self.attributes[attribute].first).unwrap_or(0);
        let (class_count, stat_count) = (first(46).min(count), first(47));
        let mut bought = 0u32;
        for class in classes[..class_count].iter().copied() {
            let mut stats = [0u8; STATS as usize];
            let mut listed = 0usize;
            for stat in 0..STATS {
                if buyable(world, player, class, stat) {
                    stats[listed] = stat;
                    listed += 1;
                }
            }
            shuffle(world, &mut stats[..listed]);
            for (at, stat) in stats[..stat_count.min(listed)].iter().copied().enumerate() {
                for _ in 0..=at {
                    if buyable(world, player, class, stat) {
                        // The computer's slot 44 (`PayUpgrade` 0043f565) adds the demand first.
                        world.upgrade_demand(player, class, stat);
                        let paid = world.pay(player, &price(world, player, class, stat));
                        assert!(paid, "a level whose price is at hand is paid");
                        world.apply_level(player, class, stat);
                        bought += 1;
                    }
                }
            }
        }
        assert!(count <= LISTED_MAX, "the units listed");
        assert!(bought as usize <= class_count * 136, "at most 1 + 2 + ... + 16 a class");
        bought
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::{ACTIVITY, Selection};
    use crate::computer::{ATTRIBUTE_COUNT, Attribute, Computers, Difficulty, Roster};
    use crate::upgrades::{ATTACK, HIT_POINTS, Upgrade};
    use crate::world::tests::Fixture;

    /// Class 1 (made for 100 food) may be improved in attack and hit points, each level costing
    /// half its price times the level, to a maximum of 2. With attributes 46 and 47 at 2 and a
    /// group of four of class 1 selected, a medium player with activity 8 on shuffles the class
    /// four times over (0045720d looks for a class already listed in the wrong vector; three
    /// draws), so its first two places are both class 1. The first lists both stats, shuffles
    /// them (one draw), buys the first once and the second twice, at once and paid: 50, then 50
    /// and 100 food; the second finds only the first stat below its maximum (no draw) and buys
    /// its second level for 100. On easy, without activity 8, or with unit improvements off,
    /// nothing is bought and nothing drawn.
    #[test]
    fn a_group_buys_its_classes_improvements() {
        let mut fixture = Fixture::new();
        fixture.classes[1].upgrade = 0;
        fixture.classes[1].tech_id = 9990;
        let costs = [0, 0, 100, 0, 0, 0, 0];
        let tech = crate::techs::Tech { id: 9990, costs, object: 1, ..Default::default() };
        fixture.techs.push(tech);
        let mut upgrade = Upgrade { maximum: 2, ..Upgrade::default() };
        for stat in [ATTACK, HIT_POINTS] {
            (upgrade.increase[usize::from(stat)], upgrade.cost[usize::from(stat)]) = (0.1, 0.5);
        }
        fixture.upgrades = std::vec![upgrade];
        let mut attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        attributes[46].first = 2;
        attributes[47].first = 2;
        let roster = Roster { citizen: 2, town_center: 4, ..Roster::default() };
        let mut selection = Selection { count: 2, ..Selection::NONE };
        selection.classes[..2].copy_from_slice(&[(1, 3), (1, 1)]);
        let mut run = |difficulty, activity: bool, allowed: u8| {
            let mut world = fixture.world(5);
            world.set_stockpile(1, [0, 0, 1000, 0, 0, 0, 0]);
            world.options.unit_improvements = allowed;
            let computers = Computers::new(&world, 1 << 1, &attributes, roster, difficulty);
            let mut computer = computers.computer(&world, 1);
            computer.activities = u16::from(activity) << ACTIVITY;
            let before = world.random_state();
            let bought = computers.improve_selected(&computer, &mut world, &selection);
            let levels = world.kind(1, 1).bought;
            let food = world.player(1).unwrap().stockpile[2];
            let after = world.random_state();
            let mut again = fixture.world(5);
            assert_eq!(again.random_state(), before, "the same seed");
            let mut draws = 0;
            while again.random_state() != after && draws < 32 {
                again.random_below(2);
                draws += 1;
            }
            (bought, draws, levels, food)
        };
        let (bought, drew, levels, food) = run(Difficulty::Medium, true, 1);
        assert_eq!((bought, drew), (4, 4), "three levels, then one; both lists shuffled");
        let both = [levels[usize::from(ATTACK)], levels[usize::from(HIT_POINTS)]];
        assert_eq!(both, [2, 2], "both stats to their maximum");
        assert_eq!(food, 1000 - 2 * (50 + 100), "each level paid at its price");
        for (difficulty, activity, allowed) in [
            (Difficulty::Easy, true, 1),
            (Difficulty::Medium, false, 1),
            (Difficulty::Hard, true, 0),
        ] {
            let (bought, drew, _, food) = run(difficulty, activity, allowed);
            assert_eq!((bought, drew, food), (0, 0, 1000), "the gate closed");
        }
    }

    /// The units at hand add their classes to the selection's (the second walk of 0045720d):
    /// with a selection of no class and a unit of class 1 at hand, class 1's levels are bought,
    /// more classes than the selection lists. This panicked in play.
    #[test]
    fn a_unit_at_hand_adds_its_class() {
        let mut fixture = Fixture::new();
        fixture.classes[1].upgrade = 0;
        fixture.classes[1].tech_id = 9990;
        let costs = [0, 0, 100, 0, 0, 0, 0];
        let tech = crate::techs::Tech { id: 9990, costs, object: 1, ..Default::default() };
        fixture.techs.push(tech);
        let mut upgrade = Upgrade { maximum: 1, ..Upgrade::default() };
        let attack = usize::from(ATTACK);
        (upgrade.increase[attack], upgrade.cost[attack]) = (0.1, 0.5);
        fixture.upgrades = std::vec![upgrade];
        let mut attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        attributes[46].first = 2;
        attributes[47].first = 1;
        let roster = Roster { citizen: 2, town_center: 4, ..Roster::default() };
        let mut world = fixture.world(5);
        world.set_stockpile(1, [0, 0, 1000, 0, 0, 0, 0]);
        world.options.unit_improvements = 1;
        let id = world.spawn(1, 1, 5.5, 5.5, None).unwrap();
        let computers = Computers::new(&world, 1 << 1, &attributes, roster, Difficulty::Medium);
        let mut computer = computers.computer(&world, 1);
        computer.activities = 1 << ACTIVITY;
        let mut selection = Selection::NONE;
        selection.units.push(id);
        assert_eq!(selection.count, 0, "no class selected");
        assert_eq!(computers.improve_selected(&computer, &mut world, &selection), 1);
        assert_eq!(world.kind(1, 1).bought[attack], 1, "the unit's class improved");
    }
}
