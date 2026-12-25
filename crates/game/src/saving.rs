//! What saving a game changes in the game that goes on.
//!
//! The original's `SaveGame` (00540aca, through `SaveGameFromMessage_004b890f` for a save every
//! peer makes) writes its objects through their own `Save` methods, and three of those write
//! fields of the object they save, so a game that was saved plays on differently from one that
//! was not. Every `Save` reached from there was read for writes to its object (2026-12-20,
//! `notes/saved-games-format.md` 6):
//!
//! - **The plan** (`EEComputerPlayer::Save` 0043ded9): the byte `+0xef6`, set whenever the plan's
//!   timer is (`FUN_0043dcf4`), is cleared before it is written. The player's next think finds it
//!   clear and times the plan afresh from then (`Think` 0043f91a, after the centers and before
//!   the war state), so the plan waits its whole interval again (attribute 68).
//! - **The building counts** (`EECPCivilizationManager::Save_0046dc72`): the byte `+0x74` is set,
//!   as after the counts run, so the next update (0046e2c7) takes its own time as the counts'
//!   and they wait 30 s more.
//! - **Gathering with no resource** (`EEUGGather::Save` 00611268): a gather goal whose resource
//!   is gone (none, or `RTSUnit+0x2b` clear: [`crate::units::Unit::deleted`]) loses its two modes
//!   (`+0x40`, `+0x41`) and heads for its storage.
//!
//! The wall manager's save (00499a82) would end a plan whose route query is not done, but the
//! planner's query runs to its end as it is asked (`crate::computer::wall_route`), so that branch
//! never runs. The calamities' (0053d352) writes each one's target id over the same id
//! (`SetTargetUnit` 004a8577 keeps it), and a military aid package's (004812a5) a town's point
//! that nothing else reads.

use crate::behavior::{Mode, Target};
use crate::world::World;

impl World<'_> {
    /// The game is being saved: changes what the original's `Save` methods change (see the
    /// module). To be called as the save is made, between two ticks; a second call before the
    /// next tick changes nothing more.
    pub fn game_saved(&mut self) {
        let tick = self.tick();
        for computer in self.computer_state.players.iter_mut().flatten() {
            computer.saved();
        }
        for index in 0..u32::try_from(self.units().len()).expect("a bounded table") {
            self.forget_gone_resources(index);
        }
        assert_eq!(self.tick(), tick, "a save moves no time");
        assert!(self.players[0].present || self.computer_state.players[0].is_none(), "no thinker");
    }

    /// Unit `index`'s gather goals, the head and those waiting, each without a mode when its
    /// resource is gone (`EEUGGather::Save` 00611268).
    fn forget_gone_resources(&mut self, index: u32) {
        let unit = self.units()[crate::map::index(index)];
        let gone = |world: &World<'_>, target: Target| match target {
            Target::Gather { resource, mode, .. } if mode != Mode::Storage => {
                resource.and_then(|id| world.unit(id)).is_none_or(|u| u.deleted)
            }
            _ => false,
        };
        let cleared = |target: &mut Target| {
            let Target::Gather { mode, .. } = target else { unreachable!("a gather goal") };
            *mode = Mode::Storage;
        };
        if gone(self, unit.goal.target) {
            // The goal's point is its own (`+0x20`), kept whatever its resource.
            self.hold_gather_point(index);
            cleared(&mut self.unit_mut(index).goal.target);
        }
        for at in 0..unit.queued.len() {
            let mut goal = self.goals_queued(&unit)[crate::map::index(at)];
            if gone(self, goal.target) {
                cleared(&mut goal.target);
                self.goal_queued_set(index, at, goal);
            }
        }
        let unit = &self.units()[crate::map::index(index)];
        assert!(!gone(self, unit.goal.target), "the head has no mode without its resource");
        assert!(self.goals_queued(unit).iter().all(|g| !gone(self, g.target)), "nor any waiting");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::tests::Fixture;

    /// A gather goal at its resource keeps its mode through a save while the resource is in the
    /// world, dead or not, and loses it once the resource is deleted or was never there; so does
    /// one waiting in the queue (00611268). Its point stays.
    #[test]
    fn a_save_clears_the_mode_of_a_goal_without_its_resource() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(1);
        let worker = world.spawn(1, 1, 5.5, 6.5, None).unwrap();
        let tree = world.spawn(0, 1, 8.5, 3.5, None).unwrap();
        let at = world.index_of(worker).unwrap();
        let goal = |resource, mode| crate::behavior::Goal {
            target: Target::Gather { resource, storage: None, mode },
            ..world.units()[crate::map::index(at)].goal
        };
        let (head, waiting, lost) = (
            goal(Some(tree), Mode::Resource),
            goal(Some(tree), Mode::Waiting),
            goal(None, Mode::Resource),
        );
        world.unit_mut(at).goal = head;
        for goal in [waiting, lost] {
            world.goal_push_back(at, goal, None);
        }
        let modes = |world: &World<'_>| {
            let unit = world.units()[crate::map::index(at)];
            let mode = |target| match target {
                Target::Gather { mode, .. } => mode,
                _ => unreachable!("gathers"),
            };
            let queued = world.goals_queued(&unit);
            (mode(unit.goal.target), mode(queued[0].target), mode(queued[1].target))
        };
        world.game_saved();
        assert_eq!(modes(&world), (Mode::Resource, Mode::Waiting, Mode::Storage), "it stands");
        let point = world.gather_point(&world.units()[crate::map::index(at)]);
        let gone = world.index_of(tree).unwrap();
        world.unit_mut(gone).deleted = true;
        world.game_saved();
        assert_eq!(modes(&world), (Mode::Storage, Mode::Storage, Mode::Storage), "it is gone");
        assert_eq!(world.gather_point(&world.units()[crate::map::index(at)]), point, "its own");
    }
}
