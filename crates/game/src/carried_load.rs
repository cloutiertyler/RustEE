//! A file's passengers and parked airplanes put back aboard their holders.
//!
//! A unit aboard a transport, or an airplane parked at an airport or carrier, is saved off the
//! map with its holder's id (`+0x1d8`, `EEComplexUnit::Restore` step 3), and the holder saves
//! its occupant list (`+0x6c`, the third id list of step 1), in the order the passengers
//! boarded (`EEComplexUnit::LoadOccupant_005e8715` appends) **[sure]**. Once every unit
//! exists, `ResolveReferences` (005e6024) points each unit at its holder and hands the ones
//! whose holder has no room or does not list them to the stranded list, which the start kills
//! (`crate::original`'s `kill_stranded`, `notes/players.md` 9.5).
//!
//! **The port** holds a passenger as `Ferry::Carried` with its place in the list
//! (`Unit::boarded`, counted from 1) and the holder's position, as `World::board` leaves one
//! (`crate::transport`). So each holder with room lists its
//! occupants in order, and each listed unit still alive and held, not already aboard
//! another, goes aboard it. A held unit no holder lists keeps no link: it is garrisoned for good
//! (`crate::garrison`) or held by the scenario.

use crate::transport::Ferry;
use crate::world::World;

impl World<'_> {
    /// Puts each unit the file's holders list aboard its holder; returns how many.
    pub(crate) fn restore_carried(&mut self, chunk: &[u8]) -> Result<u32, scenario::Error> {
        let mut carried = 0u32;
        scenario::players::read(chunk, &mut |_| {}, &mut |holder| {
            if holder.links.occupant_count == 0 {
                return;
            }
            let Some(host) = self.index_of(holder.unit_id) else { return };
            let carrier = self.units[crate::map::index(host)];
            if !carrier.alive || self.class_of(&carrier).transport_capacity < 1 {
                return;
            }
            let mut place = 0u32;
            scenario::players::occupants(chunk, &holder, &mut |id| {
                place += 1;
                if self.carry_loaded(host, id, place) {
                    carried += 1;
                }
            });
            assert!(place <= holder.links.occupant_count, "the listed occupants");
        })?;
        assert!(carried <= self.unit_count, "each unit once");
        let held = self.units[..crate::map::index(self.unit_count)].iter().filter(|u| u.held);
        assert!(carried as usize <= held.count(), "a carried unit is held");
        Ok(carried)
    }

    /// Unit `id` aboard the holder at `host`, `place` in its list, when it is a living held unit
    /// not aboard any yet.
    fn carry_loaded(&mut self, host: u32, id: u32, place: u32) -> bool {
        let Some(index) = self.index_of(id).filter(|i| *i != host) else { return false };
        let unit = self.units[crate::map::index(index)];
        if !unit.alive || !unit.held || unit.ferry != Ferry::None {
            return false;
        }
        let carrier = self.units[crate::map::index(host)];
        let aboard = &mut self.units[crate::map::index(index)];
        aboard.ferry = Ferry::Carried { transport: carrier.id };
        aboard.boarded = place;
        (aboard.x, aboard.y) = (carrier.x, carrier.y);
        self.moved(index);
        self.rosters.mark(crate::rosters::Mark::Carried, index);
        assert!(place > 0, "counted from 1");
        assert!(self.units[crate::map::index(index)].held, "aboard is off the map");
        true
    }
}
