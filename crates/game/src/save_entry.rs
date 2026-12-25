//! A unit's whole entry of the players chunk written from the world alone
//! (`notes/saved-games-format.md` 6): the class id and the two flags (`EEPlayer::virtual_12`
//! 00558cdd), `RTSUnit::Save` (00628e8e), `EEUnit::Save` (00616ebf) and, for a complex unit,
//! `EEComplexUnit::Save` (005e6c29) with its goals.
//!
//! No byte comes from a file: the entry starts as the one the original writes for a unit its
//! class has just made (`World::fresh_entry`, `scenario::fresh`), and the unit's own state is
//! written over it as a save over a file's entry writes it (`crate::save_record`). What the
//! port does not hold yet therefore shows as a fresh unit's value, which the users' saves
//! compare field by field against the original's (`users_campaigns`'
//! `every_saved_unit_writes_from_the_world_alone`).

use crate::restore_goals::Groups;
use crate::world::World;
use scenario::Error;
use scenario::persist::{Field, Output, Reader};
use scenario::players::OFF_MAP;
use scenario::players_fields as fields;

/// The longest fresh entry: four goal queues and sixteen turrets.
const FRESH_BYTES_MAX: usize = 548 + 4 * 13 + 16 * 4;

impl World<'_> {
    /// Writes unit `index`'s entry from the world alone into `out` and returns its length;
    /// `groups` are its owner's patrol groups, which its patrol goals name. A unit that leaves
    /// no entry (deleted, or dead with nothing left) writes its class id and a zero byte. The
    /// second half of `out` holds the entry's lists on the way: `Error::OutputSmall` when either
    /// half is too small.
    pub fn save_entry(
        &self,
        index: u32,
        groups: &Groups<'_>,
        out: &mut [u8],
    ) -> Result<u32, Error> {
        let unit = &self.units()[crate::map::index(index)];
        if self.leaves_no_entry(unit) {
            let mut empty =
                fields::Unit { class_id: u32::from(unit.class), ..fields::Unit::blank() };
            return write(&mut empty, out);
        }
        let mut written = None;
        let (out, room) = out.split_at_mut(out.len() / 2);
        self.with_entry(index, (groups, room), &mut |entry| {
            let mut entry = *entry;
            written = Some(write(&mut entry, out)?);
            Ok(())
        })?;
        let written = written.ok_or(Error::Malformed)?;
        assert!(written > 0, "an entry has its class at least");
        assert!(crate::map::index(written) <= out.len(), "inside the output");
        Ok(written)
    }

    /// Hands `emit` unit `index`'s entry made from the world alone: the one its class makes with
    /// the unit's own state over it. The unit must leave one
    /// ([`World::leaves_no_entry`]). `room` is for its lists ([`World::save_record`]).
    pub(crate) fn with_entry(
        &self,
        index: u32,
        (groups, room): (&Groups<'_>, &mut [u8]),
        emit: &mut scenario::rewrite::Emit<'_>,
    ) -> Result<(), Error> {
        let unit = &self.units()[crate::map::index(index)];
        assert!(!self.leaves_no_entry(unit), "a unit with an entry");
        let fresh = self.fresh_entry(unit);
        let mut base = [0u8; FRESH_BYTES_MAX];
        let length = crate::map::index(fresh.bytes()?);
        let base = base.get_mut(..length).ok_or(Error::TooLarge)?;
        fresh.write((0, 0), unit.id, base);
        let mut entry = fields::Unit::blank();
        let mut reader = Reader::new(base);
        entry.persist(&mut reader)?;
        assert!(reader.at_end(), "the fresh entry whole");
        let tile =
            if unit.held { (OFF_MAP, OFF_MAP) } else { crate::original::tile_of(self, unit, true) };
        entry.rts.tile = [tile.0, tile.1];
        entry.rts.flag_28 = u8::from(self.queued_dead(unit));
        let full = self.kind(unit.owner, unit.class).hit_points.max(1);
        entry.unit.hit_points = crate::save_record::signed_ratio(unit, full);
        let (kind, amount) = crate::original::resource_of(self, unit, fresh.resource.0);
        (entry.unit.word_38, entry.unit.word_40) = (kind, amount);
        if entry.complex_unit.is_none() {
            return emit(&entry);
        }
        assert_eq!(entry.rts.unit_id, unit.id, "the unit's own entry");
        self.save_record(index, &entry, (groups, room), emit)
    }
}

/// `entry` written into `out`; its length.
fn write(entry: &mut fields::Unit<'_>, out: &mut [u8]) -> Result<u32, Error> {
    let mut output = Output::new(out);
    entry.persist(&mut output)?;
    let written = output.written();
    assert!(written >= 5, "the class id and the flag");
    assert!(entry.present != 0 || written == 5, "an empty entry holds nothing more");
    Ok(written)
}
