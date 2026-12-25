//! A computer player's part of the players chunk in full: what `EEComputerPlayer::Save`
//! (0043ded9) writes after `EEPlayer::Save`, and `EEComputerPlayer::Load` (004321de) reads:
//! the combat manager, the civilization manager, the exploration manager, the player's own
//! words and groups, its tuning values and the closing scalars
//! (`notes/scenario-players-format.md` 4). Described once for both directions
//! (`crate::persist`), as `crate::players_fields` describes the rest of the player.

use crate::{
    Error,
    persist::{Field, List, SignedList, Stream, record},
    players_fields::{EPOCHS, Point2},
};

/// The computer players' per-epoch lists.
const EPOCH_LISTS: usize = EPOCHS;

record! {
    /// An attack-group base record (`FUN_0047c5f9`): a tile, a word, a signed word, a word.
    pub struct GroupBase {
        pub tile: Point2,
        pub word: u32,
        pub signed: i32,
        pub tail: u32,
    }
}

record! {
    /// An attack-group task (`EECPAGTask::virtual_1`).
    pub struct GroupTask {
        pub base: GroupBase,
        pub words: [u32; 2],
        pub float: f32,
        pub signed: [i32; 2],
        pub flags: [u8; 2],
    }
}

record! {
    /// An attack-group order (`FUN_00441d0b`).
    pub struct GroupOrder {
        pub base: GroupBase,
        pub words: [u32; 3],
        pub signed: [i32; 2],
        pub word: u32,
        pub flag: u8,
        pub tail: i32,
    }
}

record! {
    /// A sub-group member (`EECPAttackSubGroupUnit::Load` 00463d6d, after its kind): a base,
    /// `+0x44`, `+0x48`, `+0x78`, `+0x7c`, three bytes `+0x80..`, `+0x54`, four floats
    /// (`+0x6c`, `+0x64`, `+0x60`, `+0x68`), `+0x50`, `+0x58`, `+0x5c`.
    pub struct Member {
        pub kind: i32,
        pub base: GroupBase,
        pub words: [u32; 4],
        pub flags: [u8; 3],
        pub word_54: i32,
        pub floats: [f32; 4],
        pub word_50: u32,
        pub words_58: [i32; 2],
    }
}

record! {
    /// A tile and a word.
    pub struct Spot {
        pub tile: Point2,
        pub word: u32,
    }
}

record! {
    /// `EECPAttackSubGroup::Load` (0045cfea) for every kind: the members, the spots, a
    /// rectangle, two bases, a task, then 68 bytes of state. `word_c` (`+0x1d4`) is the
    /// sub-group's kind again, which `EECPAttackGroup::Save` (00456d76) writes before the record.
    pub struct SubGroupCommon<'a> {
        pub members: List<'a, Member>,
        pub spots: List<'a, Spot>,
        pub rectangle: [i32; 4],
        pub bases: [GroupBase; 2],
        pub task: GroupTask,
        pub signed: [i32; 2],
        pub float: f32,
        pub words: [u32; 8],
        pub word_a: i32,
        pub word_b: u32,
        pub word_c: i32,
        pub flags: [u8; 4],
        pub tail: [i32; 2],
    }
}

record! {
    /// `EECPASGLand::Load` (0044aa6b) after the sub-group: two bases, two words, a flag, two
    /// tiles, spots.
    pub struct LandPart<'a> {
        pub bases: [GroupBase; 2],
        pub word: u32,
        pub signed: i32,
        pub flag: u8,
        pub tiles: [Point2; 2],
        pub spots: List<'a, Spot>,
    }
}

/// A sub-group: its kind, the common part, and a land group's or a transport's own fields.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SubGroup<'a> {
    pub kind: i32,
    pub common: SubGroupCommon<'a>,
    /// Kinds 0, 5, 8 and above.
    pub land: Option<LandPart<'a>>,
    /// Kinds 3 and 4 (`EECPASGTransport::Load` 00450bf5): the carried land sub-group's id and a
    /// word.
    pub transport: Option<(u32, i32)>,
}

impl<'a> Field<'a> for SubGroup<'a> {
    fn blank() -> Self {
        let group =
            SubGroup { kind: 0, common: SubGroupCommon::blank(), land: None, transport: None };
        assert!(group.transport.is_none(), "no transport by default");
        group
    }

    fn persist<S: Stream<'a>>(&mut self, stream: &mut S) -> Result<(), Error> {
        self.kind.persist(stream)?;
        let (land, transport) = match self.kind {
            0 | 5 | 8.. => (true, false),
            1 | 2 | 6 | 7 => (false, false),
            3 | 4 => (false, true),
            _ => return Err(Error::Unsupported),
        };
        self.common.persist(stream)?;
        let part = self.land.get_or_insert_with(LandPart::blank);
        if land {
            part.persist(stream)?;
        } else {
            self.land = None;
        }
        let (carried, word) = self.transport.get_or_insert((0, 0));
        if transport {
            carried.persist(stream)?;
            word.persist(stream)?;
        } else {
            self.transport = None;
        }
        assert_eq!(self.land.is_some(), land, "a land group's fields");
        assert_eq!(self.transport.is_some(), transport, "a transport's fields");
        Ok(())
    }
}

record! {
    /// `EECPAttackGroup::virtual_1` (00455a2f): a task, sub-groups, orders, a tail.
    pub struct AttackGroup<'a> {
        pub task: GroupTask,
        pub subgroups: List<'a, SubGroup<'a>>,
        pub orders: List<'a, GroupOrder>,
        pub word: u32,
        pub half: u16,
        pub flag: u8,
    }
}

record! {
    /// A personnel request item.
    pub struct RequestItem {
        pub words: [u32; 3],
        pub flag: u8,
    }
}

record! {
    /// A personnel request (`FUN_00481d95`), led by its key.
    pub struct Request<'a> {
        pub key: i32,
        pub items: List<'a, RequestItem>,
        pub float: f32,
        pub signed: i32,
        pub half: u16,
        pub word: i32,
        pub tile: Point2,
        pub tail: [u32; 2],
    }
}

/// A military aid package slot (`FUN_00480d08`): a flag, then the package when it is set.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Package<'a> {
    pub present: u8,
    /// The units, a tile, a word, a float, two signed words, three words.
    pub package: Option<(List<'a, u32>, [u32; 9])>,
}

impl<'a> Field<'a> for Package<'a> {
    fn blank() -> Self {
        let package = Package { present: 0, package: None };
        assert!(package.package.is_none(), "an empty slot");
        package
    }

    fn persist<S: Stream<'a>>(&mut self, stream: &mut S) -> Result<(), Error> {
        stream.u8(&mut self.present)?;
        let (units, words) = self.package.get_or_insert((List::EMPTY, [0; 9]));
        if self.present != 0 {
            units.persist(stream)?;
            words.persist(stream)?;
        } else {
            self.package = None;
        }
        assert_eq!(self.package.is_some(), self.present != 0, "a package with its flag");
        Ok(())
    }
}

record! {
    /// The combat manager (`FUN_004708a1`, at the player's `+0xb8c`).
    pub struct CombatManager<'a> {
        /// The personnel (`EECPPersonnel::virtual_1` 00482d0a): pairs, requests, a word, the
        /// units the AI may take into attack groups.
        pub pairs: List<'a, [u32; 2]>,
        pub requests: List<'a, Request<'a>>,
        pub personnel_word: u32,
        pub personnel: List<'a, u32>,
        /// The attack groups (`FUN_004513d3`) and a word.
        pub groups: List<'a, AttackGroup<'a>>,
        pub groups_word: i32,
        /// Military aid (`FUN_0047648f`).
        pub aid_word: u32,
        pub aid_flag: u8,
        pub packages: List<'a, Package<'a>>,
        pub aid_tail: u32,
        pub aid_units: List<'a, u32>,
        pub aid_last: u32,
        /// The manager's own words and flags, the tasks a scenario listed for the player
        /// (`+0x14`) and those at hostile targets (`+0x24`), each from the last to the first, a
        /// flag and two lists.
        pub words: [u32; 2],
        pub flags: [u8; 2],
        pub tasks: SignedList<'a, GroupTask>,
        pub hostile_tasks: SignedList<'a, GroupTask>,
        pub flag: u8,
        pub list_a: SignedList<'a, u32>,
        pub list_b: SignedList<'a, [i32; 3]>,
    }
}

record! {
    /// A class entry of `FUN_0048f8d6`: the class, a word, a half word, a signed word.
    pub struct ClassEntry {
        pub class: u32,
        pub word: u32,
        pub half: u16,
        pub signed: i32,
    }
}

record! {
    /// The civilization manager (`FUN_0046d4a7`, at the player's `+0xb90`), its helpers' parts
    /// in turn.
    pub struct CivilizationManager<'a> {
        /// `FUN_0048c5b2`.
        pub lists_a: [List<'a, u32>; 7],
        pub signed_a: [i32; 7],
        pub words_a: [u32; 7],
        pub flags_a: [u8; 9],
        pub tail_a: [u32; 4],
        /// `FUN_00467d18`.
        pub places: [List<'a, Spot>; EPOCH_LISTS],
        pub place_tile: Point2,
        pub place_word: u32,
        /// `FUN_00485d95`.
        pub list_c: List<'a, i32>,
        pub lists_c: [List<'a, i32>; EPOCH_LISTS],
        pub word_c: u32,
        pub signed_c: i32,
        pub flag_c: u8,
        /// `FUN_0048f8d6`.
        pub classes: [List<'a, ClassEntry>; EPOCH_LISTS],
        pub pairs_d: List<'a, [u32; 2]>,
        pub signed_d: i32,
        pub flag_d: u8,
        /// The manager's own 28 bytes.
        pub flags_e: [u8; 4],
        pub word_e: u32,
        pub flag_e: u8,
        pub word_f: u32,
        pub flags_f: [u8; 3],
        pub words_f: [u32; 3],
        /// `FUN_00499178`.
        pub pairs_g: List<'a, [u32; 2]>,
        pub list_g: List<'a, u32>,
        pub tiles_g: [Point2; 3],
        pub floats_g: [f32; 2],
        pub word_g: u32,
        pub flag_g: u8,
        pub tail_g: u32,
        /// Then two words and a flag.
        pub words_h: [u32; 2],
        pub flag_h: u8,
    }
}

record! {
    /// A computer player's group (`FUN_004887b3`): its units, a word, a flag.
    pub struct ComputerGroup<'a> {
        pub units: List<'a, u32>,
        pub word: u32,
        pub flag: u8,
    }
}

record! {
    /// The tuning values (`FUN_00431697` sets them): 570 bytes, `+0xefa` first, the cost
    /// reduction on medium (`+0xbb4`) as word 0, the Cheat toggle (`+0xefb`) as byte 1 of the
    /// nine at 437, the difficulty (`+0xba4`) as word 0 of the last run, and the reductions on
    /// easy and hard (`+0xd48`, `+0xd4c`) as its words 7 and 8.
    pub struct Tuning {
        pub byte_efa: u8,
        pub words: [u32; 109],
        pub flags: [u8; 9],
        pub tail: [u32; 31],
    }
}

record! {
    /// What `EEComputerPlayer::Load` reads after `EEPlayer::Load`, in the note's order.
    pub struct Computer<'a> {
        /// 1, 2.
        pub combat: CombatManager<'a>,
        pub civilization: CivilizationManager<'a>,
        /// 3: the exploration manager (`EECPExplorationManager::virtual_2` 0047afa9).
        pub explored: List<'a, u32>,
        pub exploration_flags: [u8; 2],
        pub exploration_list: List<'a, u32>,
        /// 4: `+0xba0`, the land favourite `+0xba8`, `+0xedc`, four flags, `+0xed8`, the Active
        /// flag `+0xef9`.
        pub word_ba0: u32,
        pub land_favorite: u32,
        pub word_edc: u32,
        pub flags: [u8; 4],
        pub word_ed8: u32,
        pub active: u8,
        /// 5.
        pub groups: List<'a, ComputerGroup<'a>>,
        /// 6.
        pub tuning: Tuning,
        /// 7.
        pub pairs: List<'a, [u32; 2]>,
        /// 8: a word, a flag, 32 words.
        pub closing_word: u32,
        pub closing_flag: u8,
        pub closing: [u32; 32],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::persist::measure;

    /// The fixed-size records are as long as the loaders read them: the base 20 bytes, a task
    /// 42, an order 49, a member 4 + 71, the tuning block 570 and a blank computer player's
    /// closing scalars 133.
    #[test]
    fn records_have_the_loaders_sizes() {
        assert_eq!(measure(&GroupBase::blank()).unwrap(), 20);
        assert_eq!(measure(&GroupTask::blank()).unwrap(), 42);
        assert_eq!(measure(&GroupOrder::blank()).unwrap(), 49);
        assert_eq!(measure(&Member::blank()).unwrap(), 4 + 71);
        assert_eq!(measure(&Tuning::blank()).unwrap(), 570);
        assert_eq!(measure(&Request::blank()).unwrap(), 4 + 4 + 30);
        let mut closing = [0u8; 133];
        let blank = Computer::blank();
        let written = measure(&blank).unwrap();
        assert!(written > 570 + 133, "the tuning and closing scalars");
        let mut stream = crate::persist::Output::new(&mut closing);
        let (mut word, mut flag, mut words) =
            (blank.closing_word, blank.closing_flag, blank.closing);
        word.persist(&mut stream).unwrap();
        flag.persist(&mut stream).unwrap();
        words.persist(&mut stream).unwrap();
        assert_eq!(stream.written(), 133);
    }
}
