//! What a tech costs with what it still needs (`EETechTree::SumCosts` 005bbc04,
//! `notes/economy.md` 4.4): a computer player's random research (`AttemptRandomResearch`
//! 004858d9) queues a tech only when its stock exceeds this sum.
//!
//! From a tech, while the id is below 100000: a node that is not available, or already
//! researched, ends that branch; otherwise its price of resources 2 to 6 (`GetCost` with the
//! producer and factor 1) is added, then the walk goes on to the tech of the node's first
//! producer class (`class+0x4e0`) unless that is the node itself, to its first three
//! prerequisites, and last, in place, to its fourth. Nothing is visited only once: a tech two
//! branches need is added twice, as the original's recursion adds it. The port walks with an
//! explicit stack.

use crate::techs::{TECH_COUNT_MAX, Tech};
use crate::world::{STOCKPILE_SLOTS, World};

/// The ids the walk holds at once: a node pushes at most five. **[port]**
const STACK_MAX: usize = 256;
/// The nodes the walk visits at most; the shipped tree's longest chain is a handful. **[port]**
const VISITS_MAX: usize = TECH_COUNT_MAX;
/// The id that names no tech (`100000`).
const NO_TECH: i32 = 100_000;

impl World<'_> {
    /// `SumCosts` (005bbc04) for `player` from tech `tech_id`: its price and what its
    /// unresearched needs cost, resources 2 to 6 (slots 0 and 1 stay 0).
    pub fn sum_costs(&self, player: u8, tech_id: i32) -> [i32; STOCKPILE_SLOTS] {
        assert!(self.player(player).is_some(), "a player in the game");
        let mut sum = [0i32; STOCKPILE_SLOTS];
        let mut stack = [0i32; STACK_MAX];
        let (mut length, mut visits) = (1usize, 0usize);
        stack[0] = tech_id;
        while length > 0 && visits < VISITS_MAX {
            length -= 1;
            let id = stack[length];
            visits += 1;
            let Some(tech) = self.costed_node(player, id) else { continue };
            let price = self.node_price(player, &tech);
            for slot in 2..=6 {
                sum[slot] = sum[slot].saturating_add(price[slot]);
            }
            // Pushed so that the producer's tech is taken first, then the prerequisites in
            // their order; the sum does not depend on the order.
            let mut next = [NO_TECH; 5];
            next[0] = self.first_producer_tech(&tech).filter(|t| *t != id).unwrap_or(-1);
            next[1..].copy_from_slice(&tech.prerequisites);
            for id in next.into_iter().rev() {
                if (0..NO_TECH).contains(&id) {
                    crate::room::push("techs a cost waits for", &mut stack, &mut length, id);
                }
            }
        }
        assert!(sum[..2] == [0, 0], "slots 0 and 1 hold no resource");
        assert!(length == 0, "a tech's price walks more than {VISITS_MAX} techs");
        sum
    }

    /// The node `id` when the walk adds it: a tech of the tree, available, not researched.
    fn costed_node(&self, player: u8, id: i32) -> Option<Tech> {
        let at = self.rules.techs.binary_search_by_key(&id, |t| t.id).ok()?;
        let tech = self.rules.techs[at];
        let position = u16::try_from(at).expect("under TECH_COUNT_MAX");
        let reached = tech.is_epoch() && tech.id <= i32::from(self.player_state(player).epoch);
        if !self.available(player, &tech) || reached || self.researched(player, position) {
            return None;
        }
        assert_eq!(tech.id, id, "the node asked for");
        Some(tech)
    }

    /// A node's price with factor 1 (`GetCost`): a tech that makes an object is priced for its
    /// class, an epoch as an epoch, any other at its record's costs.
    fn node_price(&self, player: u8, tech: &Tech) -> [i32; STOCKPILE_SLOTS] {
        let class =
            u16::try_from(tech.object).ok().filter(|c| usize::from(*c) < self.rules.classes.len());
        let price = match class {
            Some(class) => self.price(player, class, tech),
            None => self.research_price(player, tech),
        };
        assert!(tech.object < 0 || class.is_some() || price == tech.costs, "a raw price");
        price
    }

    /// The tech of `tech`'s first producer class (`class+0x4e0`), when it has one.
    fn first_producer_tech(&self, tech: &Tech) -> Option<i32> {
        if tech.producer_count == 0 || tech.producers[0] == 0 {
            return None;
        }
        let class = usize::try_from(tech.producers[0]).ok()?;
        let made = self.rules.classes.get(class)?.tech_id;
        assert!(class < self.rules.classes.len(), "a class of the rules");
        assert!(tech.producer_count > 0, "a producer");
        Some(made)
    }
}

#[cfg(test)]
mod tests {
    use crate::techs::Tech;
    use crate::world::tests::Fixture;

    /// A research tech 1100 (10 food) made at class 3, whose tech 1050 (40 food, a building
    /// never built) needs 1020 (5 food, researched): the sum is 10 + 40, the researched need
    /// adding nothing; once the building's tech is researched, 10 alone.
    #[test]
    fn a_tech_costs_what_it_still_needs() {
        let mut fixture = Fixture::new();
        fixture.classes[3].tech_id = 1050;
        let food = |amount| [0, 0, amount, 0, 0, 0, 0];
        let mut research = Tech { id: 1100, costs: food(10), ..Tech::default() };
        research.producers[0] = 3;
        research.producer_count = 1;
        let building = Tech {
            id: 1050,
            costs: food(40),
            object: 3,
            prerequisites: [1020, 0, 0, 0],
            ..Tech::default()
        };
        let need = Tech { id: 1020, costs: food(5), ..Tech::default() };
        fixture.techs.splice(0..0, [Tech { id: 0, ..Tech::default() }]);
        for added in [need, building, research] {
            let at = fixture.techs.partition_point(|t| t.id < added.id);
            fixture.techs.insert(at, added);
        }
        let mut world = fixture.world(5);
        assert!(world.grant(1, 1020));
        assert_eq!(world.sum_costs(1, 1100)[2], 50, "the tech and its producer's building");
        assert!(world.grant(1, 1050));
        assert_eq!(world.sum_costs(1, 1100)[2], 10, "the tech alone");
        assert_eq!(world.sum_costs(1, 1100)[..2], [0, 0], "no resource in slots 0 and 1");
    }
}
