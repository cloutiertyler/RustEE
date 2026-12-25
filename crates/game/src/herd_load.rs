//! A file's herds (`EEPlayer::Load` step 20, `notes/herds.md` 7): each player's list at
//! `+0x7e0`, read by `EEPlayerLoadObjectList_0049e277` and put back together by
//! `EEHerd::RestoreAfterLoad_0049e6df` once every unit exists **[sure unless marked]**.
//!
//! **The record** (`0049e277`, in file order): the animal record's index `+0xa4`, the owner
//! `+0xac` (a player's index), the leader `+0xb0` and the threat `+0xb4` (ids, -1 for none), the
//! roaming rectangle (`LoadRect4_00417206` reads x min, y min, x max, y max), the herd id `+0xf6`,
//! a float `+0xb8`, breeds `+0xf8`, the kind `+0xbc`, `+0xc0`, the state `+0xc4`, the next birth
//! `+0xcc`, `+0xe4`, next due `+0xd4`, `+0xd8`, the join distance squared `+0xe8`, the size
//! `+0xf0`, the area `+0xf4`, the stalk check `+0xd0`, two points (the threat's tile `+0x9c`
//! first, then `+0x94`: `LoadPoint2i_00417198` writes to ECX, which 0049e430 and 0049e440 set
//! to those in that order), the members' ids, and the hunt timers
//! `+0xe0`, `+0xdc` and `+0xc8`. `+0xb8`, `+0xc0`, `+0xe4`, `+0xd8`, `+0xc8` and `+0x94` are
//! read by nothing the port has; the herd is active (`Reset` 0049d31b sets `+0xf9`).
//!
//! **Putting it back** (`0049e6df`): the owner becomes the player, the record its entry, and the
//! join distance squared the record's (`+0x68` squared); each member id from the back is
//! looked up (-1 or a missing unit is dropped, a found one points at the herd, `+0x200`); with
//! members, a record that is not the first member's kind (`class+0x5d0`) is replaced by it; the
//! leader and the threat are looked up (-1 none); the area is the first member's
//! (`GetUnitTileAreaId_0041e111`); the members' tiles, from the back, go to `AddPoint` (0049d502,
//! the area's slot 2: the point set made afresh, the rectangle widened with a draw only when
//! the game is not loading or the file's rectangle is under 5 tiles both ways, then
//! `UpdateLeader`); and the members still growing (`+0x240` under 1.0,
//! `CollectMembersBelowThreshold_0049ddb9`) are counted (`+0xec`).
//!
//! **A member's own state** is the unit's record (`EEComplexUnit::Restore` 005e191d): its
//! mother `+0x1e4` (step 10's last word), its size `+0x240`, next growth `+0x314` and next
//! wander `+0x310` (step 12's float and second and third words).
//!
//! **[port]** A file with a herd of more than [`crate::herds::MEMBERS_MAX`] members, or with more
//! herds than the port keeps, is refused before it is loaded (`crate::load_room`). A size factor outside (0, 1] is taken as grown. The world's last herd id
//! (`DAT_00918e68`, the world's `+0xb68`) is not in the players' chunk but the world chunk's
//! (`crate::original`'s settings, applied after the herds); without one the highest id loaded
//! stands for it. A herd left with no member is not kept.

use crate::herds::{GROWN, Herd, KILLED, MEMBERS_MAX, NO_UNIT};
use crate::world::World;
use scenario::players_fields as fields;

/// An id the file writes for none.
const NONE: u32 = u32::MAX;

impl World<'_> {
    /// Every player's herds in `chunk`, in player order and each player's list order, appended
    /// to the world's (which hold none yet). Returns how many herds were kept.
    pub(crate) fn restore_herds(&mut self, chunk: &fields::Chunk<'_>) -> u32 {
        assert_eq!(self.herds.count, 0, "a world with no herd yet");
        let first = usize::from(self.herds.count);
        for (slot, player) in (0u8..).zip(chunk.players.iter()) {
            // A world lent no storage keeps no herds.
            if self.player(slot).is_none() || self.herds.room() == 0 {
                continue;
            }
            for record in player.player.objectives.iter() {
                if let Some(herd) = self.loaded_herd(&record) {
                    let count = usize::from(self.herds.count);
                    let at = crate::room::place("herds", count, self.herds.room());
                    self.herds.herds[at] = herd;
                    self.herds.count += 1;
                }
            }
        }
        self.restore_members(chunk);
        let last = usize::from(self.herds.count);
        for at in first..last {
            self.settle_loaded_herd(at);
        }
        let highest = self.herds.all().iter().map(|h| h.id).max().unwrap_or(0);
        self.herds.last_id = self.herds.last_id.max(highest);
        assert!(last <= crate::herds::HERDS_MAX, "a bounded table");
        assert!(self.herds.all().iter().all(|h| h.member_count > 0), "every herd has members");
        u32::try_from(last - first).expect("a bounded table")
    }

    /// A herd from its file record, its members looked up; `None` when its owner is no player,
    /// its state is none the herds know, or no member is left.
    fn loaded_herd(&self, record: &fields::Objective<'_>) -> Option<Herd> {
        let [animal, owner, leader, threat] = record.words;
        let owner = u8::try_from(owner).ok().filter(|o| self.player(*o).is_some())?;
        let mode = u8::try_from(record.words_b[2]).ok().filter(|m| *m <= KILLED)?;
        let mut herd = Herd::EMPTY;
        (herd.owner, herd.mode, herd.id) = (owner, mode, record.half_a);
        let [x_min, y_min, x_max, y_max] = record.rectangle;
        if x_min > x_max || y_min > y_max {
            return None;
        }
        herd.roam = (x_min, y_min, x_max, y_max);
        herd.breeds = record.flag != 0;
        herd.birth_at = record.words_b[3];
        herd.due = record.words_b[5];
        herd.size_maximum = u32::try_from(record.signed[1]).unwrap_or(0);
        herd.join_squared = record.signed[0];
        herd.area = record.half_b;
        herd.stalk_at = record.word;
        // The file's first point is the threat's tile (`+0x9c`, read first at 0049e436).
        herd.threat_tile = (record.points[0][0], record.points[0][1]);
        (herd.chase_until, herd.hunt_at) = (record.tail[0], record.tail[1]);
        // The members, looked up from the back and kept in the file's order.
        let mut kept = 0usize;
        for id in record.units.iter() {
            let found = self.unit(id).is_some_and(|u| u.alive) && id != NONE;
            if found && herd.members[..kept].iter().all(|m| m.id != id) {
                crate::room::place("loaded herd's members", kept, MEMBERS_MAX);
                herd.members[kept].id = id;
                (herd.members[kept].size, herd.members[kept].mother) = (GROWN, NO_UNIT);
                kept += 1;
            }
        }
        if kept == 0 {
            return None;
        }
        herd.member_count = u8::try_from(kept).expect("at most eight");
        // The record: the file's, unless the first member is of another kind.
        let first = *self.unit(herd.members[0].id).expect("looked up above");
        let kind = self.herd_animal(&first).map_or(animal, |a| u32::try_from(a.index).unwrap_or(0));
        herd.kind = u16::try_from(kind).ok()?;
        if let Some(record) = self.animals.of_index(herd.kind) {
            herd.join_squared = record.join_distance * record.join_distance;
        }
        herd.leader = self.loaded_reference(leader);
        herd.threat = self.loaded_reference(threat);
        assert!(herd.member_count > 0, "a member left");
        assert!(herd.roam.0 <= herd.roam.2, "a rectangle");
        Some(herd)
    }

    /// A unit a herd names by id: [`NO_UNIT`] for the file's none or a unit that is not there.
    fn loaded_reference(&self, id: u32) -> u32 {
        let found = if id == NONE || self.unit(id).is_none() { NO_UNIT } else { id };
        assert!(found == NO_UNIT || found == id, "the id or none");
        assert!(found == NO_UNIT || self.unit(found).is_some(), "a unit of the world");
        found
    }

    /// Each member's own state from its unit's record: size, next growth and wander, mother.
    fn restore_members(&mut self, chunk: &fields::Chunk<'_>) {
        let mut restored = 0u32;
        let first_complex = self.first_unit_complex();
        for player in chunk.players.iter() {
            for bucket in player.player.roster.buckets.iter() {
                for unit in bucket.iter() {
                    let Some(saved) = unit.complex_unit else { continue };
                    let id = unit.rts.unit_id;
                    let Some(at) = self.herd_of(id) else { continue };
                    let herd = &mut self.herds.herds[at];
                    let position = herd.position(id).expect("the herd holds it");
                    let member = &mut herd.members[position];
                    let size = saved.motion.float_a;
                    member.size = if size > 0.0 && size <= GROWN { size } else { GROWN };
                    member.grow_at = saved.motion.words_a[1];
                    member.wander_at = saved.motion.words_a[2];
                    let mother = saved.counters[3];
                    // `ResolveReferences` (005e6024) reads only -1 as none, and looks 0 up as it
                    // does any id: the world's first unit, when it is a complex one.
                    let named = mother != NONE && (mother != 0 || first_complex);
                    member.mother = if named { mother } else { NO_UNIT };
                    assert!(named || member.mother == NO_UNIT, "none is written one way");
                    restored += 1;
                }
            }
        }
        assert!(restored <= self.unit_count, "each unit once");
        assert!(usize::from(self.herds.count) <= crate::herds::HERDS_MAX, "a bounded table");
    }

    /// The rest of `RestoreAfterLoad` for herd `at`: the first member's area, the point set
    /// and rectangle from the members' tiles (with the leader), and the members growing.
    fn settle_loaded_herd(&mut self, at: usize) {
        let herd = self.herds.herds[at];
        let first = *self.unit(herd.members[0].id).expect("a member that exists");
        self.herds.herds[at].area = self.herd_area(Self::herd_tile(&first));
        let animal = self.animals.of_index(herd.kind).copied().unwrap_or_default();
        self.rebuild_herd_points(at, animal, true);
        let growing = herd.members().iter().filter(|m| m.size < GROWN).count();
        self.herds.herds[at].growing = u32::try_from(growing).expect("at most eight");
        assert!(self.herds.herds[at].growing <= u32::from(herd.member_count), "members");
        assert_eq!(self.herds.herds[at].member_count, herd.member_count, "the members stay");
    }
}
