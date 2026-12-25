//! How `EEActiveGroup::DispatchGoal` (005dd463) walks its group, whose members can leave while
//! it does **[sure, read from the disassembly; checked against NeoEE, hunt seed 81006]**.
//!
//! The walk takes the group's count once, at its start, and asks for member 0, 1, 2 and so on
//! up to it (slot 0x14, 0055d81b), which reads the group's vector (`+0x24`) without a look at
//! its end. A member whose goal is refused at once enters Idle, and Idle's entry takes it out of
//! its group (`crate::active_groups`, `World::group_leave_idle`; `RemoveUnitAt_005f6ec9` erases
//! it from the vector). Two original bugs follow, both kept:
//!
//! - the members behind the one that left move up a place, so the next is passed over and keeps
//!   the goal it had;
//! - past the vector's new end its old memory still holds the last members, so the walk's last
//!   turns go to a unit that may have had its own turn, and is out of the group, already.
//!
//! So five citizens sent to a bush with no room left, a, b, c, d and e, are given the order as
//! a, c, e, e and e, and b and d go on with what they did. The acknowledgement that most orders
//! draw after the walk is drawn only when a member is left.

use crate::active_groups::{MEMBERS_MAX, NO_GROUP};
use crate::command::Command;
use crate::world::World;

/// A group's vector during a walk: the units held, and the memory past them as erasing left it.
struct Held {
    memory: [u32; MEMBERS_MAX],
    count: usize,
}

impl Held {
    fn new(members: &[u32]) -> Held {
        assert!(members.len() <= MEMBERS_MAX, "a bounded group");
        let mut memory = [0u32; MEMBERS_MAX];
        memory[..members.len()].copy_from_slice(members);
        let held = Held { memory, count: members.len() };
        assert_eq!(&held.memory[..held.count], members);
        held
    }

    /// Erases every unit that `stays` denies: those behind it move up, and the last place keeps
    /// what it held.
    fn keep(&mut self, stays: impl Fn(u32) -> bool) {
        let before = self.count;
        for at in (0..before).rev() {
            if !stays(self.memory[at]) {
                self.memory.copy_within(at + 1..self.count, at);
                self.count -= 1;
            }
        }
        assert!(self.count <= before, "units only leave");
        assert!(self.memory[..self.count].iter().all(|unit| stays(*unit)), "the rest stay");
    }
}

impl World<'_> {
    /// `DispatchGoal`'s walk of the group in `slot`, just built of `members`: `turn` for each
    /// member the walk comes to, as the module says. Returns how many are left in the group.
    /// With no slot free for the group (`None`), every member has its turn **[port]**.
    pub(crate) fn walk_group(
        &mut self,
        (slot, members): (Option<u16>, &[u32]),
        mut turn: impl FnMut(&mut Self, u32),
    ) -> usize {
        assert!(members.len() <= MEMBERS_MAX, "a bounded group");
        let Some(slot) = slot else {
            for &index in members {
                turn(self, index);
            }
            return members.len();
        };
        assert!(slot != NO_GROUP, "a group's slot");
        let (joined, turns) = self.group_members(slot);
        let mut held = Held::new(&joined[..turns]);
        for at in 0..turns {
            turn(self, held.memory[at]);
            held.keep(|index| self.units()[crate::map::index(index)].group == slot);
        }
        held.count
    }

    /// [`World::walk_group`] giving each member order `order` with the message's `fields`.
    pub(crate) fn dispatch_group(
        &mut self,
        group: (Option<u16>, &[u32]),
        (command, order): (Command, u8),
        fields: (u32, u32),
    ) -> usize {
        assert!(group.0.is_none() || !group.1.is_empty(), "a group has members");
        let turn = |world: &mut Self, index| world.dispatch_member((command, order), index, fields);
        let left = self.walk_group(group, turn);
        assert!(left <= group.1.len(), "members only leave");
        left
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The module's example: of five units each of which leaves on its turn, the second and the
    /// fourth are passed over and the last has three turns; when none leaves, each has one.
    #[test]
    fn a_member_that_leaves_shifts_the_walk() {
        let mut held = Held::new(&[1, 2, 3, 4, 5]);
        let mut turns = [0u32; 5];
        for (at, turn) in turns.iter_mut().enumerate() {
            let left = held.memory[at];
            *turn = left;
            held.keep(|unit| unit != left);
        }
        assert_eq!(turns, [1, 3, 5, 5, 5]);
        assert_eq!(&held.memory[..held.count], &[2, 4], "those passed over stay");
        let mut whole = Held::new(&[7, 8]);
        whole.keep(|_| true);
        assert_eq!(&whole.memory[..whole.count], &[7, 8]);
    }

    /// Two that leave at once (a woken waiter beside the unit whose turn it is) are both erased,
    /// from the back, and the memory past the end keeps the last unit.
    #[test]
    fn several_can_leave_in_one_turn() {
        let mut held = Held::new(&[1, 2, 3, 4]);
        held.keep(|unit| unit != 1 && unit != 3);
        assert_eq!(held.count, 2);
        assert_eq!(&held.memory[..4], &[2, 4, 4, 4]);
    }
}
