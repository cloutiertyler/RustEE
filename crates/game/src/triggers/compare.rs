//! Condition kind 2, a player attribute compared with a constant or with other players'
//! (`FUN_005aa80b` case 2; `notes/triggers.md` 3).
//!
//! The players of the spec (`+0x64`) are walked in order. Each one's attribute (`+0x50`) is
//! read (`FUN_005aacc4`, which draws for attribute 0) and compared (`FUN_005aa6e4`, unsigned):
//! with the constant (`+0x5c`), or, when `+0x85` is set, with each player of the other spec
//! (`+0x68`), resolved afresh for every player walked, and their attribute (`+0x54`). Over the
//! other players an any-spec holds when one comparison does and stops there; any other spec
//! holds when all do, reading every player's attribute even after one fails. Over the walked
//! players the same: an any-spec stops at the first that holds, any other reads them all. A
//! spec that names nobody fails.

use super::{Condition, Pick, Triggers};
use crate::world::World;

impl Triggers<'_> {
    /// Whether a kind-2 condition holds.
    pub(super) fn attribute_holds(&mut self, condition: &Condition, world: &mut World<'_>) -> bool {
        assert_eq!(condition.kind, 2, "a player attribute condition");
        let players = self.players(condition.players, world, Pick::Every);
        let mut holds = false;
        let mut first = true;
        for player in players.iter() {
            let difficulty = self.setup.difficulty;
            let value =
                super::conditions::attribute(world, (player, difficulty), condition.attribute);
            let passed = if condition.compare_players {
                self.against_others(condition, value, world)
            } else {
                compare(value, condition.comparison, condition.value)
            };
            if players.any {
                holds = passed;
                if holds {
                    break;
                }
            } else {
                holds = (first || holds) && passed;
            }
            first = false;
        }
        assert!(!holds || players.mask != 0, "tests over nobody fail");
        assert!(condition.comparison <= 4 || !holds, "an unknown comparison never holds");
        holds
    }

    /// `value` compared with the attribute of each player the other spec names now.
    fn against_others(&mut self, condition: &Condition, value: u32, world: &mut World<'_>) -> bool {
        let others = self.players(condition.other_players, world, Pick::Every);
        let mut holds = false;
        let mut first = true;
        for other in others.iter() {
            let pair = (other, self.setup.difficulty);
            let theirs = super::conditions::attribute(world, pair, condition.other_attribute);
            if others.any {
                holds = compare(value, condition.comparison, theirs);
                if holds {
                    break;
                }
            } else {
                // The comparison is skipped once one has failed; the attribute is still read.
                holds = (first || holds) && compare(value, condition.comparison, theirs);
            }
            first = false;
        }
        assert!(!holds || others.mask != 0, "a comparison with nobody fails");
        assert!(condition.compare_players);
        holds
    }
}

/// `FUN_005aa6e4`: 0 `<`, 1 `<=`, 2 `==`, 3 `>=`, 4 `>`, unsigned; any other never holds.
fn compare(value: u32, comparison: u32, other: u32) -> bool {
    let holds = match comparison {
        0 => value < other,
        1 => value <= other,
        2 => value == other,
        3 => value >= other,
        4 => value > other,
        _ => false,
    };
    assert!(comparison <= 4 || !holds);
    assert!(comparison != 2 || holds == (value == other));
    holds
}
