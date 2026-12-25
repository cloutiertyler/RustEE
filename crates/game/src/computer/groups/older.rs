//! The attack groups of a save older than version 271, so a game saved before still loads.
//!
//! Until then every sub-group was written at one length, with room for sixteen members, sixteen
//! units held and sixteen open slots, at twelve places a group, and a player had 32 groups. What
//! a sub-group holds besides is written as it was, in the same order, so a head is the old words
//! with the three lists and their counts taken out.

use super::{
    AIR, ENEMIES_AT, EXPIRY_AT, FERRIES, GROUPS_MAX, Group, HEAD_WORDS, HEADER_WORDS, HELICOPTER,
    Head, ID_AT, LAND, MEMBER_WORDS, Member, NEAR_ENEMIES, OBJECT_AT, Room, SEA, SEA_SPLIT, SPLIT,
    SUBMARINE, Slot, SubGroup, store::Groups, taken,
};

/// The groups a player had, and the entries of each of a sub-group's lists.
pub(crate) const OLD_GROUPS: usize = 32;
/// The group slots of a save of versions 271 to 281.
pub(crate) const LIMITED_GROUPS: usize = 60;
const OLD_LIST: usize = 16;
/// The place now of the sub-group at each old place: land's, the sea's, the air's, the split,
/// the helicopters', the submarines', the sea's split, the second split and the transports.
const PLACES: [usize; 12] = [
    LAND,
    SEA,
    AIR,
    SPLIT,
    HELICOPTER,
    SUBMARINE,
    SEA_SPLIT,
    SPLIT + 1,
    FERRIES,
    FERRIES + 1,
    FERRIES + 2,
    FERRIES + 3,
];
/// The open slots' words: their classes two to a word, then how many, with the ordered marks.
const WANTED_WORDS: usize = OLD_LIST / 2;
/// How many units filled a slot before each open one, a byte each.
const EARLIER_WORDS: usize = OLD_LIST / 4;
const _: () = assert!(OLD_GROUPS <= GROUPS_MAX, "every old slot is one now");
const _: () = assert!(ID_AT + 1 == OBJECT_AT, "the marks lay between the id and the object");

/// The slots of an old request: the units `held`, from the last slot to the first, and the open
/// ones (`tally`: how many, then the ordered marks), each with how many units came before it.
/// `None` for one no request made.
fn slots_of(
    sub: &mut SubGroup,
    held: &[u32],
    (wanted, tally, earlier): (&[u32; WANTED_WORDS], u32, &[u32; EARLIER_WORDS]),
) -> Option<()> {
    let [open, spare, low, high] = tally.to_le_bytes();
    let (open, ordered) = (usize::from(open), u16::from_le_bytes([low, high]));
    if spare != 0 || held.len() + open > OLD_LIST || u32::from(ordered) >> open != 0 {
        return None;
    }
    let mut units = held.iter().rev();
    let mut filled = 0usize;
    for at in 0..open {
        let before = usize::from(earlier[at / 4].to_le_bytes()[at % 4]);
        while filled < before {
            sub.slots.push(Slot { unit: *units.next()?, ..Slot::OPEN });
            filled += 1;
        }
        let class = u16::try_from(wanted[at / 2] >> (at % 2 * 16) & 0xffff).expect("masked");
        sub.slots.push(Slot { unit: 0, class, ordered: ordered >> at & 1 == 1 });
    }
    for unit in units {
        sub.slots.push(Slot { unit: *unit, ..Slot::OPEN });
    }
    assert_eq!(sub.slots.len(), held.len() + open, "every slot");
    assert!(sub.slots.len() <= OLD_LIST, "as many as it had room for");
    Some(())
}

/// The next old sub-group of `next`'s words, or `None` for one no game made.
fn sub_group<E>(next: &mut impl FnMut() -> Result<u32, E>) -> Result<Option<SubGroup>, E> {
    let mut words = [0u32; HEAD_WORDS];
    let header: [u32; HEADER_WORDS] = taken(next)?;
    words[..HEADER_WORDS].copy_from_slice(&header);
    let (count, held) = (words[0] >> 16 & 0xff, words[8] & 0xff);
    words[0] &= !(0xff << 16);
    words[8] &= !0xff;
    let (count, held) = (count as usize, held as usize);
    let mut members = [Member::EMPTY; OLD_LIST];
    let mut known = count <= OLD_LIST && held <= OLD_LIST;
    for (at, member) in members.iter_mut().enumerate() {
        let read = Member::from_words(&taken::<{ MEMBER_WORDS - 1 }, E>(next)?);
        known &= read.is_some_and(|read| at < count || read == Member::EMPTY);
        *member = read.unwrap_or(Member::EMPTY);
    }
    let enemies: [u32; NEAR_ENEMIES] = taken(next)?;
    words[ENEMIES_AT..EXPIRY_AT].copy_from_slice(&enemies);
    let units: [u32; OLD_LIST] = taken(next)?;
    let wanted: [u32; WANTED_WORDS] = taken(next)?;
    let tally = next()?;
    for word in &mut words[EXPIRY_AT..=ID_AT] {
        *word = next()?;
    }
    let earlier: [u32; EARLIER_WORDS] = taken(next)?;
    for word in &mut words[OBJECT_AT..] {
        *word = next()?;
    }
    let Some(mut sub) = Head::from_words(&words).filter(|_| known) else { return Ok(None) };
    // An old list ended where the near enemies do.
    let long = |count: u16| usize::from(count) > NEAR_ENEMIES;
    if long(sub.enemy_count) || long(sub.structure_count) {
        return Ok(None);
    }
    for member in &members[..count] {
        sub.members.push(*member);
    }
    let read = slots_of(&mut sub, &units[..held], (&wanted, tally, &earlier));
    // What it names by place is where that place is now.
    if let Some(old) = usize::from(sub.partner).checked_sub(1) {
        let Some(place) = PLACES.get(old) else { return Ok(None) };
        sub.partner = u16::try_from(place + 1).expect("a place and one");
    }
    let known = read.is_some() && (sub.requested || sub.slots.is_empty());
    let idle = sub.occupied() || sub.state == super::IDLE;
    assert_eq!(sub.members.len(), count, "every member");
    Ok((known && idle).then_some(sub))
}

impl Groups {
    /// [`Groups::take_words`] for a save older than version 271.
    pub(crate) fn take_old_words<E>(
        &mut self,
        (player, slot): (u8, usize),
        next: &mut impl FnMut() -> Result<u32, E>,
        write: bool,
    ) -> Result<Option<Room>, E> {
        assert!(slot < OLD_GROUPS, "a slot an old save had");
        let Some(group) = Group::from_words(taken(next)?) else { return Ok(None) };
        if group.mission.is_none() {
            return Ok(None);
        }
        if write {
            self.begin(player, slot, group);
        }
        let mut room = Room::default();
        for place in PLACES {
            let Some(sub) = sub_group(next)? else { return Ok(None) };
            if !sub.view().told() {
                continue;
            }
            room.subs += 1;
            room.members += sub.members.len();
            room.slots += sub.slots.len();
            if write {
                self.put((player, slot, place), &sub);
            }
        }
        assert!(room.subs <= PLACES.len(), "one a place");
        Ok(Some(room))
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use crate::computer::groups::{KIND_ATTACK, Mission, RALLY};
    use std::vec::Vec;

    /// `sub` as version 268 wrote it, `partner` naming an old place.
    fn old_words(sub: &SubGroup, partner: u16) -> Vec<u32> {
        let lists = (&sub.enemies[..], &sub.structures[..], &sub.crowds[..]);
        let head = Head { partner, ..sub.head }.words(lists, sub.used());
        let mut words = head[..HEADER_WORDS].to_vec();
        let held: Vec<u32> = sub.held().collect();
        words[0] |= sub.count() << 16;
        words[8] |= u32::try_from(held.len()).unwrap();
        for at in 0..OLD_LIST {
            let member = sub.members.get(at).copied().unwrap_or(Member::EMPTY);
            words.extend(&member.words()[..MEMBER_WORDS - 1]);
        }
        words.extend(&head[ENEMIES_AT..EXPIRY_AT]);
        words.extend((0..OLD_LIST).map(|at| held.get(at).copied().unwrap_or(0)));
        let (mut wanted, mut earlier) = ([0u32; WANTED_WORDS], [0u32; EARLIER_WORDS]);
        let (mut open, mut before, mut ordered) = (0usize, 0u32, 0u32);
        for slot in &sub.slots {
            if slot.unit != 0 {
                before += 1;
                continue;
            }
            wanted[open / 2] |= u32::from(slot.class) << (open % 2 * 16);
            earlier[open / 4] |= before << (open % 4 * 8);
            ordered |= u32::from(slot.ordered) << open;
            open += 1;
        }
        words.extend(wanted);
        words.push(u32::try_from(open).unwrap() | ordered << 16);
        words.extend(&head[EXPIRY_AT..=ID_AT]);
        words.extend(earlier);
        words.extend(&head[OBJECT_AT..]);
        words
    }

    /// A group as version 268 wrote it reads back with its members, its request's slots in
    /// order and its sub-groups at their places now, the land one and its transport still
    /// naming each other; cut short, or with a count past sixteen, it is refused.
    #[test]
    fn an_old_group_reads_back() {
        let blank = SubGroup::from(Head::EMPTY);
        let head = Head { state: RALLY, kind: KIND_ATTACK, active: true, id: 9, ..Head::EMPTY };
        let mut land = SubGroup::asking(head, &[], &[]);
        for id in [70, 71, 70] {
            land.members.push(Member { id, due_ms: 5, ..Member::default() });
        }
        let open = |class| Slot { unit: 0, class, ordered: class == 4 };
        for slot in [open(3), Slot::filled(81), open(4), Slot::filled(80)] {
            land.slots.push(slot);
        }
        let mut split = SubGroup::manned(head, &[90]);
        (split.id, split.ordinal) = (10, 1);
        let mut ferry = SubGroup::manned(Head { carrier: 3, id: 11, ..Head::EMPTY }, &[91]);
        ferry.ordinal = 2;
        let group =
            Group { mission: Some(Mission::Attack), enemy: 2, point: (6, 6), ..Group::default() };
        // Old place 7 is the second split's, and 9 the second transport's.
        let mut words: Vec<u32> = group.words().to_vec();
        for old in 0..PLACES.len() {
            words.extend(match old {
                0 => old_words(&land, 10),
                7 => old_words(&split, 0),
                9 => old_words(&ferry, 1),
                _ => old_words(&blank, 0),
            });
        }
        let read = |groups: &mut Groups, words: &[u32], write: bool| {
            let mut words = words.iter().copied();
            let room = groups.take_old_words((1, 3), &mut || words.next().ok_or(()), write);
            room.ok().flatten().filter(|_| words.next().is_none())
        };
        let mut groups = Groups::new();
        let room = read(&mut groups, &words, true).expect("an old group");
        assert_eq!(
            room,
            Room { subs: 3, members: 5, slots: 4, used: 0, orders: 0 },
            "what it holds"
        );
        land.partner = u16::try_from(FERRIES + 2).unwrap();
        ferry.partner = u16::try_from(LAND + 1).unwrap();
        assert!(groups.sub((1, 3, LAND)) == land, "land's, with its slots in order");
        assert!(groups.sub((1, 3, SPLIT + 1)) == split, "the second split");
        assert!(groups.sub((1, 3, FERRIES + 1)) == ferry, "its transport");
        assert_eq!(read(&mut groups, &words[..words.len() - 1], false), None, "cut short");
        let mut bad = words.clone();
        bad[2] |= 17 << 16;
        assert_eq!(read(&mut groups, &bad, false), None, "seventeen members");
    }
}
