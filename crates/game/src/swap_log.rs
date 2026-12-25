//! More of `EEPlayer::ReplaceUnitsInGroups` (00558fa5) at a tick's end (`crate::unit_swaps`,
//! `notes/players.md` 18): air traffic, and the log the lists kept outside the world follow.
//!
//! **Air traffic** (`EEAirTrafficControl::ReplaceUnits_00543710`, each player's two controls,
//! players 1 up). For each pair in order, an old airplane's size (`class+0x558`, unit class 3)
//! leaves the control's total `+0x1c` and a new airplane's joins it; and in every airport's two
//! queues an old airplane is replaced by the new one in its place when the new one is an
//! airplane, else erased (`AirportEntryRemoveAirplane_00542d4e`). The old unit is still queued
//! at the tick's end: its kill does not leave the queues (only the control's update, a
//! boarding and the airport's loss do, `RemoveFromQueues` 00543b07). The port keeps an
//! airplane's place on the airplane, and a unit rebuilt as a new one keeps its slot
//! (`crate::rebuilt`), so the new airplane already holds the old one's place and the totals are
//! derived (`World::air_totals`): only a new unit that is no airplane leaves the queues
//! ([`World::replace_in_air_traffic`]).
//!
//! The repair sites are `World::list_replacement`'s (`crate::repair_sites`). The wonder set
//! `+0x8f8` takes the new unit in the old one's place (`FUN_0055cf1d`); the port's is derived
//! from the units, where the rebuilt unit keeps its slot.
//!
//! **The log.** The selection the world keeps is repointed by the world
//! ([`World::replace_in_selections`]); the twenty saved groups and the decoder's copy of each
//! selection are kept by `lockstep` (`Selections`), and the person's selection and groups by
//! the app, and the copy of the selection into the interface's (`EESelectedGroup::CopySelection`
//! 005f92ff into `player+0x9c0`) is the app's. They follow the swaps from a log of the pairs
//! applied, each with its new unit's owner at the tick's end (the original compares the two
//! units' owners, `+0x18`; a list holds only its player's units, so the old one was the list's
//! player's). The log keeps the last [`SWAPS_MAX`] pairs and a running count; a reader keeps
//! how many it has seen. It is not saved: a loaded world starts it empty, as its readers do.

use crate::unit_swaps::SWAPS_MAX;
use crate::world::World;

/// One logged swap: the old unit, the new one and the new one's owner at the tick's end.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LoggedSwap {
    pub old: u32,
    pub new: u32,
    pub owner: u8,
}

/// The last [`SWAPS_MAX`] swaps applied, oldest overwritten first, and how many ever were.
#[derive(Clone, Copy, Debug)]
pub(crate) struct SwapLog {
    swaps: [LoggedSwap; SWAPS_MAX],
    count: u32,
}

impl SwapLog {
    #[allow(clippy::large_stack_arrays, reason = "built once, as part of the world")]
    pub(crate) const EMPTY: SwapLog =
        SwapLog { swaps: [LoggedSwap { old: 0, new: 0, owner: 0 }; SWAPS_MAX], count: 0 };
}

/// The log's length as a count.
#[allow(clippy::cast_possible_truncation, reason = "4,096, asserted below u16::MAX in unit_swaps")]
const KEPT: u32 = SWAPS_MAX as u32;
const _: () = assert!(KEPT.is_power_of_two(), "a ring indexed by the count's low bits");

impl World<'_> {
    /// How many swaps the world has applied since it was made or loaded.
    pub fn unit_swaps_logged(&self) -> u32 {
        self.swap_log.count
    }

    /// The `n`th swap applied (from 0), while the log still keeps it.
    pub fn unit_swap_logged(&self, n: u32) -> Option<LoggedSwap> {
        let count = self.swap_log.count;
        if n >= count || count - n > KEPT {
            return None;
        }
        let swap = self.swap_log.swaps[crate::map::index(n % KEPT)];
        assert_ne!(swap.old, swap.new, "a replacement is another unit");
        assert!(count - n <= KEPT, "within the ring");
        Some(swap)
    }

    /// Player `player`'s selection (`player+0x9bc`), in its order.
    pub fn selection(&self, player: u8) -> &[u32] {
        let player = usize::from(player).min(crate::world::PLAYER_COUNT_MAX - 1);
        let selection = self.moves.selected.of(player);
        assert!(selection.len() <= crate::group_move::MEMBERS_MAX, "a bounded selection");
        assert!(player < crate::world::PLAYER_COUNT_MAX, "a slot");
        selection
    }

    /// The tick's end for air traffic and the log, after the selections: each pair in order.
    pub(crate) fn log_unit_swaps(&mut self, pairs: &[(u32, u32)]) {
        let before = self.swap_log.count;
        for &(old, new) in pairs {
            self.replace_in_air_traffic(old, new);
            let owner = self.unit(new).map_or(0, |u| u.owner);
            let at = crate::map::index(self.swap_log.count % KEPT);
            self.swap_log.swaps[at] = LoggedSwap { old, new, owner };
            self.swap_log.count = self.swap_log.count.wrapping_add(1);
        }
        let logged = u32::try_from(pairs.len()).expect("a bounded list");
        assert_eq!(self.swap_log.count, before.wrapping_add(logged), "every pair logged");
        assert!(!pairs.is_empty(), "called with swaps");
    }

    /// `EEAirTrafficControl::ReplaceUnits_00543710` for one pair: the places `old` has are
    /// `new`'s, or, when that is no airplane (unit class 3), are given up with its clearance
    /// (`AirportEntryRemoveAirplane_00542d4e`). Returns whether they were given up.
    pub(crate) fn replace_in_air_traffic(&mut self, old: u32, new: u32) -> bool {
        if self.air_queues.all().iter().all(|p| p.airplane != old) {
            return false;
        }
        let index = self.index_of(new);
        let airplane =
            |at: &u32| self.class_of(&self.units[crate::map::index(*at)]).unit_class == 3;
        if index.filter(airplane).is_some() {
            self.air_queues.rename(old, new);
            return false;
        }
        self.air_queues.retain(|p| p.airplane != old);
        if let Some(at) = index {
            self.units[crate::map::index(at)].cleared = false;
        }
        assert!(self.air_queues.all().iter().all(|p| p.airplane != old), "out of the queues");
        assert!(old != new, "a replacement is another unit");
        true
    }
}

#[cfg(test)]
mod tests {
    use crate::air_queues::Place;
    use crate::behavior::airports::traffic;

    /// The log keeps each pair applied at the tick's end with its new unit's owner, counts on
    /// past its length and forgets its oldest pairs first.
    #[test]
    fn the_log_keeps_the_last_pairs_with_their_owners() {
        let mut fixture = crate::world::tests::Fixture::new();
        fixture.players = 3;
        let mut world = fixture.world(2);
        let kept = world.spawn(1, 1, 2.5, 3.5, None).unwrap();
        let given = world.spawn(2, 1, 4.5, 3.5, None).unwrap();
        world.queue_unit_swap(70, kept);
        world.queue_unit_swap(71, given);
        world.apply_unit_swaps();
        assert_eq!(world.unit_swaps_logged(), 2, "two applied");
        let first = world.unit_swap_logged(0).unwrap();
        assert_eq!((first.old, first.new, first.owner), (70, kept, 1), "the kept unit");
        assert_eq!(world.unit_swap_logged(1).unwrap().owner, 2, "the given one's owner");
        assert!(world.unit_swap_logged(2).is_none(), "nothing past the count");
        for n in 0..super::KEPT {
            world.queue_unit_swap(1000 + n, 5000 + n);
        }
        world.apply_unit_swaps();
        assert_eq!(world.unit_swaps_logged(), super::KEPT + 2, "counted on");
        assert!(world.unit_swap_logged(1).is_none(), "the oldest forgotten");
        assert_eq!(world.unit_swap_logged(2).unwrap().old, 1000, "the ring's oldest kept");
        assert_eq!(world.unit_swap_logged(2).unwrap().owner, 0, "no such unit, no owner");
    }

    /// A queued unit rebuilt as an airplane keeps its place; one rebuilt as anything else
    /// leaves the queues with its clearance.
    #[test]
    fn only_an_airplane_keeps_its_place_in_the_queues() {
        let mut fixture = crate::world::tests::Fixture::new();
        fixture.classes[1].unit_class = 3;
        let mut world = fixture.world(1);
        let plane = world.spawn(1, 1, 2.5, 3.5, None).unwrap();
        let other = world.spawn(1, 2, 4.5, 3.5, None).unwrap();
        for (id, old) in [(plane, 70), (other, 71)] {
            let index = world.index_of(id).unwrap();
            world.units[crate::map::index(index)].cleared = true;
            let place = Place { airport: 9, airplane: old, queue: traffic::LANDING };
            assert!(world.air_queues.push(place));
        }
        assert!(!world.replace_in_air_traffic(70, plane), "an airplane stays");
        assert!(world.replace_in_air_traffic(71, other), "anything else leaves");
        assert_eq!(world.traffic_of(other), traffic::NONE);
        assert!(!world.unit(other).unwrap().cleared, "with its clearance");
        let place = Place { airport: 9, airplane: plane, queue: traffic::LANDING };
        assert_eq!(world.air_queues.all(), [place], "in its place, by its new id");
    }
}
