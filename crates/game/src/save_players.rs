//! The whole players chunk of a saved game written from the world alone
//! (`EEPPlayerHelper::Save` 0053f1b4, `notes/saved-games-format.md` 6): the players in use with
//! the world, the local player, then each player's kind, its record (`World::player_record`),
//! its units in their 128 buckets (`World::save_entry`, `crate::shot_entries`) and, for a
//! computer player, its managers (`Computers::computer_record`). No byte comes from the file the
//! game started from, so a random map writes as a scenario does.
//!
//! **The buckets [sure, checked by data].** `RTSPlayer::SaveUnits` (0055fe79) writes a bucket's
//! count and its units through the player's slot 15 (0055b25c): the class id, then a byte that is
//! 0 for object 223 (`PathPoint`) alone, which ends the entry. So every patrol point is an
//! empty entry among the units, counted with them (`+0x460`), and a goal that names one finds
//! none after a load. A unit deleted, or dead with nothing left, has left the list. Within a
//! bucket the units stand in the order they joined, which is their ids' but where the first
//! left (`crate::owner_lists`).

use crate::computer::Computers;
use crate::save_player::{Identity, Pieces, Presentation};
use crate::world::World;
use scenario::Error;
use scenario::persist::{Field, List, Output};
use scenario::players_fields as fields;

/// The most entries one player's list is written with: every unit and every patrol point.
const ENTRIES_MAX: usize =
    crate::units::UNIT_COUNT_MAX as usize + crate::owner_lists::POINTS_LISTED_MAX;
/// The patrol groups one player's record is written with at most.
const GROUPS_MAX: usize = crate::patrol::GROUPS_MAX;

/// A player in the file: what the set-up gave it and what this machine's interface holds of it.
#[derive(Clone, Copy, Debug)]
pub struct Seat<'a> {
    pub identity: Identity<'a>,
    pub shown: Presentation<'a>,
}

impl World<'_> {
    /// Writes the players chunk into `out` and returns its length: a player for each of
    /// `seats`, the world first, played on this machine by `local`; the computer players are
    /// those `computers` runs. `room` holds one player's lists at a time;
    /// `Error::OutputSmall` when either is too small.
    pub fn write_players(
        &self,
        computers: Option<&Computers<'_>>,
        (seats, local): (&[Seat<'_>], u8),
        room: &mut [u8],
        out: &mut [u8],
    ) -> Result<u32, Error> {
        let count = u32::try_from(seats.len()).map_err(|_| Error::TooLarge)?;
        if seats.is_empty() || seats.len() > usize::from(self.player_count()) {
            return Err(Error::Malformed);
        }
        let mut output = Output::new(out);
        for mut word in [count, count, u32::from(local)] {
            word.persist(&mut output)?;
        }
        for (slot, seat) in (0u8..).zip(seats) {
            let mut pieces = Pieces { rest: &mut *room };
            let groups = self.patrol_groups_saved(slot, &mut pieces)?;
            let units = self.roster_saved(slot, &groups, &mut pieces)?;
            // The player's lists in one half of what is left, the managers' in the other.
            let half = pieces.rest.len() / 2;
            let (lists, managers) = pieces.rest.split_at_mut(half);
            let mut body = self.player_record(slot, (seat.identity, &seat.shown), &units, lists)?;
            body.groups = groups;
            let blank = Field::blank();
            let computer = match computers {
                Some(computers) if slot > 0 => {
                    computers.computer_record(self, slot, (&blank, managers))?
                }
                _ => None,
            };
            let kind = u32::from(computer.is_some());
            fields::Player { kind, player: body, computer }.persist(&mut output)?;
        }
        let written = output.written();
        assert!(written > 12, "the three words and the world's player");
        assert!(crate::map::index(written) <= out.len(), "inside the output");
        Ok(written)
    }

    /// Player `slot`'s units as the chunk lists them: how many, and the 128 buckets, each in the
    /// order of the player's own list ([`World::owner_nodes_saved`]).
    #[allow(clippy::large_stack_arrays, reason = "one player's ids, made as a game saves")]
    fn roster_saved<'a>(
        &self,
        slot: u8,
        groups: &crate::restore_goals::Groups<'_>,
        pieces: &mut Pieces<'a>,
    ) -> Result<fields::Roster<'a>, Error> {
        let mut ids = [0u32; ENTRIES_MAX];
        // Where each bucket's ids end.
        let mut ends = [0usize; fields::BUCKETS];
        let (mut listed, mut fits) = (0usize, true);
        self.owner_nodes_saved(slot, &mut |bucket, node| {
            let id = match self.listed_point(node) {
                Some(point) => (!point.queued).then_some(point.id),
                None => {
                    let unit = &self.units()[crate::map::index(node)];
                    (!self.leaves_no_entry(unit)).then_some(unit.id)
                }
            };
            if let Some(id) = id {
                match ids.get_mut(listed) {
                    Some(place) => (*place, listed) = (id, listed + 1),
                    None => fits = false,
                }
            }
            ends[bucket] = listed;
        });
        if !fits {
            return Err(Error::TooLarge);
        }
        // A projectile stands on its owner's list as a path point does (`World::take_id`), so its
        // entry is among the ids. One that found no room there follows **[port]**. Each has one
        // entry: the original makes a projectile of every one it reads.
        let unlisted = |bucket: usize, held: core::ops::Range<usize>| {
            let held = &ids[held];
            self.projectile_ids().filter(move |id| {
                *id >> 24 == u32::from(slot)
                    && crate::map::index(*id % scenario::players::UNIT_BUCKETS) == bucket
                    && !held.contains(id)
            })
        };
        let mut roster = fields::Roster::blank();
        let (mut from, mut total) = (0usize, 0u32);
        for (at, bucket) in roster.buckets.iter_mut().enumerate() {
            // A bucket nothing was visited in ends where the one before did.
            let end = ends[at].max(from);
            let mut entries = ids[from..end].iter().copied().chain(unlisted(at, from..end));
            let count = end - from + unlisted(at, from..end).count();
            let count = u32::try_from(count).map_err(|_| Error::TooLarge)?;
            let rest = core::mem::take(&mut pieces.rest);
            (*bucket, pieces.rest) = List::written(count, rest, &mut |out| {
                self.listed_entry(entries.next().ok_or(Error::Malformed)?, groups, out)
            })?;
            (from, total) = (end, total + count);
        }
        roster.unit_count = total;
        assert_eq!(from, listed, "every unit in its bucket");
        assert!(total as usize >= listed, "the projectiles beside them");
        Ok(roster)
    }

    /// The entry of the unit, projectile or patrol point `id` into `out`; its length.
    fn listed_entry(
        &self,
        id: u32,
        groups: &crate::restore_goals::Groups<'_>,
        out: &mut [u8],
    ) -> Result<u32, Error> {
        if let Some(index) = self.index_of(id) {
            return self.save_entry(index, groups, out);
        }
        if let Some(written) = self.projectile_entry(id, out)? {
            return Ok(written);
        }
        let class_id = u32::from(crate::start::PATH_POINT);
        let mut point = fields::Unit { class_id, ..fields::Unit::blank() };
        let mut output = Output::new(out);
        point.persist(&mut output)?;
        assert_eq!(output.written(), 5, "its class and that nothing follows");
        assert_eq!(point.present, 0, "an empty entry");
        Ok(output.written())
    }

    /// Player `slot`'s patrol groups but its towns' (step 8, `EEPlayer::Save` 0055aaa8, which
    /// skips those with `+0x1d` set; each by `FUN_00552bd3`): the group's id, its points and
    /// whether it is a loop, the last group first. The port keeps no id (`+0x18`), so the slot
    /// among its groups and one stands for it, as the goals that name it do.
    fn patrol_groups_saved<'a>(
        &self,
        slot: u8,
        pieces: &mut Pieces<'a>,
    ) -> Result<crate::restore_goals::Groups<'a>, Error> {
        let mut made = [fields::Group::blank(); GROUPS_MAX];
        let mut count = 0usize;
        for at in (0..u8::try_from(GROUPS_MAX).map_err(|_| Error::TooLarge)?).rev() {
            let group = self.patrols[usize::from(at)];
            if !group.live || group.town || group.owner != slot {
                continue;
            }
            let units = pieces.gather(self.patrols.points(at).iter().map(|point| point.id))?;
            let number = u32::from(at) + 1;
            made[count] = fields::Group { word: number, units, flag: u8::from(group.closed) };
            count += 1;
        }
        let groups = pieces.gather(made[..count].iter().copied())?;
        assert_eq!(groups.count() as usize, count, "every group");
        assert!(count <= GROUPS_MAX, "a bounded list");
        Ok(groups)
    }
}
