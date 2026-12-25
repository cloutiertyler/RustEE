//! The resource manager's demand (`EECPResourceManager+0x134`, one word for each of stockpile
//! slots 2 to 6: food, wood, stone, gold and iron), which splits the citizens among the
//! resources (`ComputeGathererTargets_0048d0a2`, `computer::economy`;
//! `notes/computer_players.md` 3.2.3).
//!
//! The demand is a counter the original keeps, not a sum of what waits. `AddDemand` (0048b9e9)
//! adds a tech's cost times a count, each amount through the player's cost hook (`AdjustCost`
//! 00430fbd, slot 27) and only when that is above 0; `RemoveDemand` (0048d050) takes it off
//! the same way. They are called:
//!
//! - `RequestUnits` (0048fb70): the units' cost times their count, for a request merged into
//!   one of its type and for one filed;
//! - `QueueBuilding` (0046802d) and `QueueBuildingAt` (00468189): the building's, once;
//! - `QueueResearch` (00485f57): a research tech's, once, an epoch's never;
//! - the civilization manager's first update (`Update` 0046e2c7): the Citizen's (class 0x20)
//!   times the citizens wanted, attribute 3's third (`+0xbdc`) times the population cap
//!   (slot 31), the product stored as `f32` and then rounded to nearest (`FUN_0048eddb`,
//!   0048ede6..0048ee06);
//! - a Citizen or Female Citizen lost (`CivManagerOnUnitAttacked` 0046e246 →
//!   `FUN_0048b2d5`): the Citizen's, once, unless its goal is a garrison's passenger goal
//!   (`EEUGLoadGarrison`, RTTI 008a2050);
//! - `PayUpgrade` (0043f565, the computer player's slot 44, before the payment): for a class
//!   whose tech is found (`class+0x4e0`, its node `FUN_004019a1`) and that has an upgrade table
//!   (`+0x410`), each of the tech's five costs times the class's price factor (`stats+0x90`, one
//!   less the cost cut) times the level about to be bought (`FUN_00556b41`) times the stat's cost
//!   share (`+0x410 + 4 + 8·stat`, the level's product stored as `f32` first), stored as `f32`,
//!   rounded to nearest (`fistp`) and passed through slot 27; any amount not 0 is added
//!   (`FUN_0048c595`). The port's computer players buy them through `computer::improvements`;
//!
//! and taken off by a building placed (`Update` 00468540, once), by what `CancelUnitRequests`
//! (0048eb80) could not take off the requests and the queues, and by every resource the player
//! takes in ([`World::income_demand`]): `EEComputerPlayer` overrides the player's slot 18
//! (0042f783; a person's 004a0215 only adds), which deliveries (`DeliverResources` 0062f4d3),
//! mines (00605b6f), refunds (`RefundCost` 005546f5, `RefundUpgrade` 0055473f,
//! `RefundFoundation` 0060c129, 00465c9f, 00468218), tributes (004ba6be), `EEMAddRemoveResources`
//! (004b3357) and the cheat (0051faaa) all go through. A trigger's change (005ac7f5) and the
//! first think's extra resources (0043f9af) write the stockpile itself and leave the demand. A
//! unit trained or a research started leaves its cost in. So the split follows what the player
//! has asked for over the game less what it has gathered; and the targets' shift of a negative least
//! demand is written back (`computer::economy`).

use super::Computer;
use crate::techs::Tech;
use crate::world::World;

/// The stockpile slots the demand keeps: food to iron.
pub(super) const DEMANDED: usize = 5;
/// The first of them (food).
pub(super) const FIRST_SLOT: usize = 2;
/// The Citizen (`DAT_00941920`, class 0x20), whose tech a lost citizen's demand is.
const CITIZEN: u16 = 0x20;
/// The Female Citizen (0x1e0), lost as a Citizen is.
const FEMALE_CITIZEN: u16 = 0x1e0;

const _: () = assert!(FIRST_SLOT + DEMANDED == crate::world::STOCKPILE_SLOTS, "food to iron");

/// `AddDemand` (0048b9e9): `tech`'s cost times `count`, each amount through the player's cost
/// hook, added where it is above 0. The original's words wrap.
pub(super) fn add(computer: &mut Computer, world: &World<'_>, tech: &Tech, count: i32) {
    change((computer.player, &mut computer.demand), world, tech, count, 1);
}

/// `RemoveDemand` (0048d050): as [`add`], taken off.
pub(super) fn remove(computer: &mut Computer, world: &World<'_>, tech: &Tech, count: i32) {
    change((computer.player, &mut computer.demand), world, tech, count, -1);
}

/// [`add`] for the tech that makes `class` (`DAT_009418a0[class] + 0x4e0`); nothing for a
/// class with none, whose node the original would not find.
pub(super) fn add_class(computer: &mut Computer, world: &World<'_>, class: u16, count: i32) {
    let before = computer.demand;
    let tech = world
        .rules
        .classes
        .get(usize::from(class))
        .and_then(|_| super::build::tech_of(world, class));
    if let Some(tech) = tech.copied() {
        add(computer, world, &tech, count);
    }
    assert!(tech.is_some() || computer.demand == before, "no tech, no demand");
    assert!(computer.player != 0, "the world keeps no demand");
}

/// [`remove`] for the tech that makes `class`.
pub(super) fn remove_class(computer: &mut Computer, world: &World<'_>, class: u16, count: i32) {
    let before = computer.demand;
    let tech = world
        .rules
        .classes
        .get(usize::from(class))
        .and_then(|_| super::build::tech_of(world, class));
    if let Some(tech) = tech.copied() {
        remove(computer, world, &tech, count);
    }
    assert!(tech.is_some() || computer.demand == before, "no tech, no demand");
    assert!(computer.player != 0, "the world keeps no demand");
}

fn change(
    (player, demand): (u8, &mut [i32; DEMANDED]),
    world: &World<'_>,
    tech: &Tech,
    count: i32,
    sign: i32,
) {
    assert!(sign == 1 || sign == -1, "added or taken off");
    let before = *demand;
    for (slot, word) in demand.iter_mut().enumerate() {
        let amount = world.adjust_cost(player, tech.costs[FIRST_SLOT + slot]);
        if amount > 0 {
            *word = word.wrapping_add(amount.wrapping_mul(count).wrapping_mul(sign));
        }
    }
    assert!(count != 0 || *demand == before, "a count of none changes nothing");
}

/// What the world's copy of a thinking player's state took meanwhile, from 0, joins the state
/// the think holds: at the think's end, and before the split reads the demand or the units in
/// training are read or changed. With no think on, the copy is the state itself and nothing moves.
pub(super) fn settle(computer: &mut Computer, world: &mut World<'_>) {
    assert!(computer.player != 0, "the world keeps no demand");
    if !world.thinking {
        return;
    }
    // The units it gained, one off those in training each, while any are counted (00490842).
    let gained = i32::try_from(core::mem::take(&mut world.gained_thinking)).expect("units made");
    if computer.in_training > 0 {
        computer.in_training = (computer.in_training - gained).max(0);
    }
    let Some(copy) = world.computer_state.players[usize::from(computer.player)].as_mut() else {
        return;
    };
    assert_eq!(computer.player, copy.player, "the same player");
    for (word, taken) in computer.demand.iter_mut().zip(&mut copy.demand) {
        *word = word.wrapping_add(core::mem::take(taken));
    }
    computer.explorers.follow(world, computer.player);
}

/// `player`'s state held apart from the world for work outside a think (an answer to an attack,
/// a wonder's, an epoch's attack, a scenario's group), until [`put_back`]: what others add to
/// the demand meanwhile, as an upgrade a new group buys (`PayUpgrade` 0043f565), gathers in the
/// world's copy from 0.
pub(super) fn held<'a>(world: &mut World<'a>, player: u8) -> Option<&'a mut Computer> {
    assert!(!world.thinking, "a think holds its own");
    let copy = world.computer_state.players[usize::from(player)].as_mut()?;
    let computer = world.spare.take().expect("one held at a time");
    computer.take_over(copy);
    copy.demand = [0; DEMANDED];
    assert_eq!(computer.player, player, "its own state");
    Some(computer)
}

/// Puts back the state [`held`], with what the world's copy gathered for its demand.
pub(super) fn put_back<'a>(world: &mut World<'a>, computer: &'a mut Computer) {
    computer.explorers.follow(world, computer.player);
    let slot = &mut world.computer_state.players[usize::from(computer.player)];
    let copy = slot.as_mut().expect("the copy left behind");
    assert_eq!(computer.player, copy.player, "the same player");
    for (word, taken) in computer.demand.iter_mut().zip(copy.demand) {
        *word = word.wrapping_add(taken);
    }
    copy.take_over(computer);
    world.spare = Some(computer);
    assert!(!world.thinking, "a think puts back its own");
}

impl super::Computers<'_> {
    /// The civilization manager's first update's demand (`Update` 0046e2c7, `FUN_0048eddb`):
    /// the Citizen's cost times the citizens wanted.
    pub(super) fn first_demand(&self, computer: &mut Computer, world: &World<'_>) {
        let wanted = self.wanted_citizens(world, computer.player);
        let citizens = i32::try_from(wanted).expect("a population");
        add_class(computer, world, CITIZEN, citizens);
        assert!(computer.updated, "on the first update");
        assert!(computer.player != 0, "the world keeps no demand");
    }
}

impl World<'_> {
    /// A resource `amount` (stockpile slot `kind`) a player takes in comes off the demand of a
    /// computer player (`EEComputerPlayer`'s slot 18, 0042f783, which calls `FUN_0048b6e8`:
    /// nothing for 0, any other taken off, a negative one added).
    pub(crate) fn income_demand(&mut self, player: u8, kind: usize, amount: i32) {
        assert!(usize::from(player) < crate::world::PLAYER_COUNT_MAX, "a player slot");
        assert!(kind < crate::world::STOCKPILE_SLOTS, "a stockpile slot");
        let Some(slot) = kind.checked_sub(FIRST_SLOT) else { return };
        if let Some(computer) = self.computer_state.players[usize::from(player)].as_mut() {
            computer.demand[slot] = computer.demand[slot].wrapping_sub(amount);
        }
    }

    /// `PayUpgrade`'s demand (0043f565) for `player` buying the next level of `stat` for
    /// `class` (see the module's notes), added to the world's copy of the player's state, which
    /// a thinking player's held state takes before it is put back.
    pub(crate) fn upgrade_demand(&mut self, player: u8, class: u16, stat: u8) {
        use crate::scalar::X87;
        let Some(computer) = &self.computer_state.players[usize::from(player)] else { return };
        assert_eq!(computer.player, player, "its own state");
        let mut demand = computer.demand;
        let kind = *self.kind(player, class);
        let Some(tech) = crate::techs::find(self.rules.techs, kind.tech_id).copied() else {
            return;
        };
        if kind.upgrade < 0 {
            return;
        }
        let share = self.upgrade_of(&kind).cost[usize::from(stat)];
        let level = World::next_level(&kind, stat);
        let scaled = (X87::load_double(f64::from(level)) * share).store();
        let factor = 1.0 - kind.cost_cut;
        for (slot, word) in demand.iter_mut().enumerate() {
            let cost = X87::load_double(f64::from(tech.costs[FIRST_SLOT + slot]));
            let product = (cost * factor * scaled).store();
            let amount = self.adjust_cost(player, X87::load(product).round());
            assert!(amount >= 0, "the cost hook holds amounts at 0");
            if amount != 0 {
                *word = word.wrapping_add(amount);
            }
        }
        let computer = self.computer_state.players[usize::from(player)].as_mut();
        computer.expect("asked above").demand = demand;
        assert!(level >= 1, "levels start at 1");
    }

    /// A computer player's Citizen or Female Citizen lost (`FUN_0048b2d5` from
    /// `CivManagerOnUnitAttacked` 0046e246): the Citizen's cost joins the demand, unless the
    /// citizen was on its way into a garrison (`EEUGLoadGarrison`), as a held town's rally sends
    /// it (`World::rally_to_held`).
    pub(crate) fn citizen_lost_demand(&mut self, unit: &crate::units::Unit) {
        let Some(computer) = &self.computer_state.players[usize::from(unit.owner)] else { return };
        assert_eq!(computer.player, unit.owner, "its own computer player");
        let mut demand = computer.demand;
        if unit.class != CITIZEN && unit.class != FEMALE_CITIZEN {
            return;
        }
        let garrisoning = matches!(
            unit.order_goal().target,
            crate::behavior::Target::Board { garrison: true, .. }
        );
        if !garrisoning {
            let known = usize::from(CITIZEN) < self.rules.classes.len();
            let tech = if known { super::build::tech_of(self, CITIZEN).copied() } else { None };
            if let Some(tech) = tech {
                change((unit.owner, &mut demand), self, &tech, 1, 1);
            }
            let computer = self.computer_state.players[usize::from(unit.owner)].as_mut();
            computer.expect("asked above").demand = demand;
        }
        assert!(unit.owner != 0, "the world keeps no demand");
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use crate::computer::{ATTRIBUTE_COUNT, Attribute, Computers, Difficulty, Roster};
    use crate::world::tests::Fixture;

    const ROSTER: Roster =
        Roster { citizen: 2, town_center: 4, house: None, barracks: None, soldiers: [None; 4] };

    /// `AddDemand` and `RemoveDemand` (0048b9e9, 0048d050): each amount passes the player's
    /// cost hook and counts only when above 0, times the count; taking a demand off can leave a
    /// word below 0, which nothing holds at 0. A tech costing 60 food, 0 wood and 30 stone adds
    /// 180 and 90 for three, and taking off five leaves -120 and -60.
    #[test]
    fn demand_counts_each_amount_above_zero() {
        let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        let mut fixture = Fixture::new();
        let world = fixture.world(3);
        let computers = Computers::new(&world, 1 << 1, &attributes, ROSTER, Difficulty::Medium);
        let mut computer = computers.computer(&world, 1);
        let tech = crate::techs::Tech {
            id: 9400,
            costs: [0, 0, 60, 0, 30, 0, 0],
            ..crate::techs::Tech::default()
        };
        super::add(&mut computer, &world, &tech, 3);
        assert_eq!(computer.demand, [180, 0, 90, 0, 0], "three of them");
        super::remove(&mut computer, &world, &tech, 5);
        assert_eq!(computer.demand, [-120, 0, -60, 0, 0], "five taken off");
        super::add(&mut computer, &world, &tech, 0);
        assert_eq!(computer.demand, [-120, 0, -60, 0, 0], "none of it");
    }

    /// A computer player's citizen lost adds the Citizen's cost (`FUN_0048b2d5`), but not one
    /// on its way into a garrison, nor a soldier, nor a person's citizen.
    #[test]
    fn a_citizen_lost_is_asked_for_again() {
        let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        let mut fixture = Fixture::new();
        fixture.classes.resize(0x21, crate::classes::Class::default());
        fixture.classes[0x20] = crate::classes::Class { tech_id: 9400, ..fixture.classes[2] };
        fixture.techs.push(crate::techs::Tech {
            id: 9400,
            costs: [0, 0, 50, 0, 0, 0, 0],
            object: 0x20,
            ..crate::techs::Tech::default()
        });
        let mut world = fixture.world(3);
        let computers = Computers::new(&world, 1 << 1, &attributes, ROSTER, Difficulty::Medium);
        let computer = computers.computer(&world, 1);
        computers.put(&mut world, computer);
        let citizen = world.spawn(1, 0x20, 5.5, 5.5, None).unwrap();
        let soldier = world.spawn(1, 2, 6.5, 5.5, None).unwrap();
        let theirs = crate::units::Unit { owner: 2, ..*world.unit(citizen).unwrap() };
        let demand = |world: &crate::world::World<'_>| computers.computer(world, 1).demand[0];
        let soldier = *world.unit(soldier).unwrap();
        world.citizen_lost_demand(&soldier);
        world.citizen_lost_demand(&theirs);
        assert_eq!(demand(&world), 0, "neither a soldier nor another player's");
        let mut unit = *world.unit(citizen).unwrap();
        world.citizen_lost_demand(&unit);
        assert_eq!(demand(&world), 50, "the Citizen's food");
        unit.goal.target = crate::behavior::Target::Board {
            container: 9,
            x: 1,
            y: 1,
            garrison: true,
            own: crate::behavior::OwnSet::LISTED,
        };
        world.citizen_lost_demand(&unit);
        assert_eq!(demand(&world), 50, "not one going into a garrison");
        crate::routes::put_behind_waypoint(&mut unit, (3, 3));
        world.citizen_lost_demand(&unit);
        assert_eq!(demand(&world), 50, "nor one walking auto waypoints to it (`+0x1ec`)");
    }

    /// A citizen the load strands dies before its player has a seat, and its cost joins the
    /// demand once the player has one (0043f736 runs the hook in a load too), but not that of one
    /// on its way into a garrison, nor for a player that is not active.
    #[test]
    fn a_stranded_citizen_is_asked_for_again() {
        let mut attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        // A medium player's whole price (`Computers::cost_reduction`).
        attributes[67].third = 100.0;
        for (active, garrison, food) in [(true, false, 50), (true, true, 0), (false, false, 0)] {
            let mut fixture = Fixture::new();
            fixture.classes.resize(0x21, crate::classes::Class::default());
            fixture.classes[0x20] = crate::classes::Class { tech_id: 9400, ..fixture.classes[2] };
            fixture.techs.push(crate::techs::Tech {
                id: 9400,
                costs: [0, 0, 50, 0, 0, 0, 0],
                object: 0x20,
                ..crate::techs::Tech::default()
            });
            let mut world = fixture.world(3);
            let citizen = world.spawn(1, 0x20, 5.5, 5.5, None).unwrap();
            if garrison {
                let index = world.index_of(citizen).unwrap();
                world.unit_mut(index).goal.target = crate::behavior::Target::Board {
                    container: 9,
                    x: 1,
                    y: 1,
                    garrison: true,
                    own: crate::behavior::OwnSet::LISTED,
                };
            }
            assert!(world.strand_loaded(citizen, true), "it dies");
            let computers = Computers::new(&world, 1 << 1, &attributes, ROSTER, Difficulty::Medium);
            world.set_ai_toggle(1, crate::world::AI_ACTIVE, active);
            computers.start(&mut world);
            computers.start(&mut world);
            let demand = computers.computer(&world, 1).demand;
            assert_eq!(demand, [food, 0, 0, 0, 0], "active {active}, garrison {garrison}");
        }
    }

    /// `PayUpgrade` (0043f565): the level's demand is each cost times the class's price factor
    /// (one less its cost cut of 0.25) times the level times the stat's share (0.5), rounded to
    /// nearest, ties to even: 100 food gives 37.5, so 38, and 30 stone 11.25, so 11; the second
    /// level doubles them, 22.5 going to 22. A player no computer plays keeps none.
    #[test]
    fn an_upgrade_bought_adds_its_price_to_the_demand() {
        use crate::upgrades::{ATTACK, Upgrade};
        let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        let mut fixture = Fixture::new();
        fixture.classes[1].upgrade = 0;
        fixture.classes[1].tech_id = 9990;
        fixture.classes[1].cost_cut = 0.25;
        let costs = [0, 0, 100, 0, 0, 30, 0];
        fixture.techs.push(crate::techs::Tech { id: 9990, costs, object: 1, ..Default::default() });
        let mut upgrade = Upgrade { maximum: 4, ..Upgrade::default() };
        upgrade.cost[usize::from(ATTACK)] = 0.5;
        fixture.upgrades = std::vec![upgrade];
        let mut world = fixture.world(3);
        let computers = Computers::new(&world, 1 << 1, &attributes, ROSTER, Difficulty::Medium);
        let computer = computers.computer(&world, 1);
        computers.put(&mut world, computer);
        world.upgrade_demand(1, 1, ATTACK);
        assert_eq!(computers.computer(&world, 1).demand, [38, 0, 0, 11, 0]);
        world.apply_level(1, 1, ATTACK);
        world.upgrade_demand(1, 1, ATTACK);
        assert_eq!(computers.computer(&world, 1).demand, [38 + 75, 0, 0, 11 + 22, 0]);
        world.upgrade_demand(2, 1, ATTACK);
        assert!(world.computer_state.players[2].is_none(), "no computer, no demand");
    }

    /// A computer player's income comes off its demand (`EEComputerPlayer`'s slot 18, 0042f783,
    /// with `FUN_0048b6e8`): a delivery, a refund and a tribute received, below 0 too; a
    /// person's only joins its stockpile. While the player thinks, the world's copy gathers
    /// what is taken from 0 and [`super::settle`] hands it to the state the think holds, once.
    #[test]
    fn income_comes_off_the_demand() {
        let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        let mut fixture = Fixture::new();
        let mut world = fixture.world(3);
        let computers = Computers::new(&world, 1 << 1, &attributes, ROSTER, Difficulty::Medium);
        let computer = computers.computer(&world, 1);
        let held = super::super::Computer { demand: [100, 50, 0, 0, 0], ..computer };
        computers.put(&mut world, held);
        let food = world.player(1).unwrap().stockpile[2];
        world.credit_delivery(1, 2, 30);
        world.give_back(1, &[0, 0, 5, 10, 0, 0, 0]);
        world.credit(1, 4, 7);
        world.credit_delivery(2, 2, 30);
        assert_eq!(world.player(1).unwrap().stockpile[2], food + 35, "both joined");
        let after = computers.computer(&world, 1);
        assert_eq!(after.demand, [65, 40, -7, 0, 0], "and came off");
        let mut thinking = after;
        world.computer_state.players[1].as_mut().unwrap().demand = [0; super::DEMANDED];
        world.thinking = true;
        world.credit(1, 2, 5);
        super::settle(&mut thinking, &mut world);
        super::settle(&mut thinking, &mut world);
        assert_eq!(thinking.demand, [60, 40, -7, 0, 0], "taken once");
    }

    /// The citizens wanted (`FUN_0048eddb`): 0.45f times a cap of 30 is just under 13.5 on the
    /// x87 and 13.5 once stored as `f32` (0048edfe), so `fistp` gives 14, not 13.
    #[test]
    fn the_citizens_wanted_are_rounded_as_stored() {
        let mut attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        attributes[3].third = 0.45;
        let mut fixture = Fixture::new();
        let mut world = fixture.world(3);
        world.population_target[1] = Some(30);
        world.set_population_limit(100);
        world.population_target[1] = Some(30);
        assert_eq!(world.population_cap(1), Some(30));
        let computers = Computers::new(&world, 1 << 1, &attributes, ROSTER, Difficulty::Medium);
        assert_eq!(computers.wanted_citizens(&world, 1), 14);
        assert!(f64::from(0.45f32) * 30.0 < 13.5, "unstored it is below the half");
    }
}
