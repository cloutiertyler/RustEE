//! Production queues (`notes/economy.md` 4.1): each building's items, the one in production
//! first, kept in one arena the world owns rather than in the unit table, so the units stay
//! small while a queue can grow far past what a person sees on the panel.
//!
//! The original's queue is a vector with no bound: `StartTrainingOrResearch_005e8908` pushes
//! without testing its length, and neither its callers (`EEMResearchTechnology::Execute`
//! 004bbe02, `TrainRequest` 0049014f, `StartQueuedResearch` 004865d3) nor the panel's click
//! (`EEUIFMGStatusButton::ButtonUp` 006573d3, which asks only `CanBuildTech`) test it. The
//! port's bounds sit well past the longest queues in the user's 52 saved games (139 items at
//! a computer's Barracks, 58 at a person's; 1,187 items in all in one game): a building holds
//! up to [`QUEUE_MAX`] items, all buildings together [`ITEMS_MAX`] **[port]**. An item past either
//! stops the game: refused, it would part it from the original's without a word.
//!
//! Each queue is a contiguous run of the arena, named by its start (`Unit::queue_at`). A queue
//! that grows moves to the arena's top unless it is there already; when the top reaches the
//! end, the arena is packed again in unit order with the growing queue last. Where a queue
//! lies is never saved, hashed or compared: whether an item fits depends only on the queue's
//! length and the items held in all, so play is the same wherever the queues lie.

use crate::units::{Item, Unit};
use crate::world::{PLAYER_COUNT_MAX, RESEARCHED_WORDS, World};

/// The most items a building's queue holds, the one in production included: far past the
/// longest the original kept in the user's saves (139), and past the 297 that a person's orders
/// queued at one Capitol against NeoEE, where a bound of 255 parted the games (mixed game 5065,
/// tick 8,554) **[port]**.
pub const QUEUE_MAX: usize = 4096;
/// The most items all queues hold at once: more than ten times the most in one of the user's
/// saves (1,187) **[port]**.
pub const ITEMS_MAX: usize = 16384;

const _: () = assert!(QUEUE_MAX <= u16::MAX as usize, "a length in a u16");
const _: () = assert!(QUEUE_MAX > 139, "past the longest queue in the saves");
const _: () = assert!(ITEMS_MAX > 10 * 1187, "far past the most items in the saves");
const _: () = assert!(ITEMS_MAX < u16::MAX as usize, "a start in a u16");
const _: () = assert!(ITEMS_MAX >= QUEUE_MAX, "a whole queue fits");

/// The arena, and beside each place the unit slot of the last queue placed to start there,
/// which packing reads to walk the queues in the order they lie.
#[derive(Debug)]
pub(crate) struct Queues {
    items: [Item; ITEMS_MAX],
    owners: [u32; ITEMS_MAX],
    /// The first place past the last queue placed: a queue at the top grows in place.
    top: u16,
    /// The items the queues hold, wherever they lie.
    held: u16,
    /// By player, the limited units in the queues that the original's count of them
    /// (`EEPlayer+0xb28`) has lost ([`World::uncount_production`]). Never saved: after a load
    /// the original counts afresh too (`RecountLimitedUnits_0055cc03`, from the load's
    /// `EEPlayer::Update` 0055a091).
    uncounted: [u8; PLAYER_COUNT_MAX],
    /// By player, the researches that may be queued though a building works on one or it is
    /// done ([`World::research_reopened`]), a bit a tech. Never saved: a load opens every node
    /// and shuts those of what is in production alone (`crate::restore_production`).
    reopened: [[u64; RESEARCHED_WORDS]; PLAYER_COUNT_MAX],
}

impl Queues {
    #[allow(clippy::large_stack_arrays, reason = "built once, as part of the world")]
    pub(crate) const EMPTY: Queues = Queues {
        items: [Item::Empty; ITEMS_MAX],
        owners: [0; ITEMS_MAX],
        top: 0,
        held: 0,
        uncounted: [0; PLAYER_COUNT_MAX],
        reopened: [[0; RESEARCHED_WORDS]; PLAYER_COUNT_MAX],
    };

    /// What decides later play (`crate::world::fields`): how many items are held, against the
    /// arena's bound, the limited units the count has lost and the researches open again. Where the
    /// queues lie is no rule's, and each unit's items are compared with it (`World::queue`).
    pub(crate) fn decides(&self) -> impl core::fmt::Debug + PartialEq + '_ {
        let Queues { items: _, owners: _, top, held, uncounted, reopened } = self;
        assert!(held <= top, "every item below the top");
        assert!(usize::from(*held) <= ITEMS_MAX, "items of the arena");
        (held, uncounted, reopened)
    }

    /// Counts one held too few, for a test that the count alone is noticed.
    #[cfg(test)]
    pub(crate) fn miscount(&mut self) {
        self.held -= 1;
    }

    /// Forgets every queue, for a load that gives them out again.
    pub(crate) fn clear(&mut self) {
        (self.top, self.held) = (0, 0);
        self.uncounted = [0; PLAYER_COUNT_MAX];
        self.reopened = [[0; RESEARCHED_WORDS]; PLAYER_COUNT_MAX];
        assert_eq!(self.top, 0);
        assert_eq!(self.held, 0);
    }
}

impl World<'_> {
    /// `unit`'s production queue, front first: the item in production, then those waiting.
    pub fn queue(&self, unit: &Unit) -> &[Item] {
        let start = usize::from(unit.queue_at);
        let items = &self.queues.items[start..start + usize::from(unit.queue_length)];
        assert!(start + items.len() <= usize::from(self.queues.top), "below the top");
        assert!(!items.is_empty() || unit.queue_at == 0, "an empty queue lies nowhere");
        items
    }

    /// The items all queues hold.
    pub fn queued_items(&self) -> u32 {
        let held = u32::from(self.queues.held);
        assert!(held <= u32::from(self.queues.top), "every item below the top");
        assert!(held as usize <= ITEMS_MAX);
        held
    }

    /// Puts `item` at place `at` of unit `index`'s queue, the items from there moving back one.
    /// The original's vector always takes one, so without room the game stops (see the module).
    pub(crate) fn queue_insert(&mut self, index: u32, at: usize, item: Item) {
        let unit = self.units[crate::map::index(index)];
        let length = usize::from(unit.queue_length);
        assert!(at <= length, "a place in the queue or just past it");
        assert!(item != Item::Empty, "an item");
        let held = usize::from(self.queues.held);
        assert!(
            length < QUEUE_MAX && held < ITEMS_MAX,
            "building {:#010x}'s queue is full: {length} of {QUEUE_MAX}, {held} of {ITEMS_MAX} \
             in all",
            unit.id
        );
        let start = self.queue_to_top(index);
        self.queues.owners[start] = index;
        let items = &mut self.queues.items;
        items.copy_within(start + at..start + length, start + at + 1);
        items[start + at] = item;
        self.queues.top += 1;
        self.queues.held += 1;
        let unit = &mut self.units[crate::map::index(index)];
        unit.queue_at = u16::try_from(start).expect("a start below ITEMS_MAX");
        unit.queue_length += 1;
        assert!(usize::from(unit.queue_length) <= QUEUE_MAX, "the bound kept");
        assert_eq!(self.queue(&self.units[crate::map::index(index)])[at], item, "in place");
    }

    /// Places unit `index`'s queue at the arena's top with one free place past it, moving it
    /// there or packing the arena first; returns its start. The caller checked for room.
    fn queue_to_top(&mut self, index: u32) -> usize {
        let unit = self.units[crate::map::index(index)];
        let (start, length) = (usize::from(unit.queue_at), usize::from(unit.queue_length));
        let top = usize::from(self.queues.top);
        let at_top = length > 0 && start + length == top;
        if at_top && top < ITEMS_MAX {
            return start;
        }
        if !at_top && top + length < ITEMS_MAX {
            // Moved whole to the top; the place it left lies unused until the next packing.
            self.queues.items.copy_within(start..start + length, top);
            self.queues.top += unit.queue_length;
            self.units[crate::map::index(index)].queue_at = u16::try_from(top).expect("bounded");
            self.queues.owners[top] = index;
            assert!(usize::from(self.queues.top) < ITEMS_MAX, "room for one more");
            return top;
        }
        self.pack_queues(index);
        // Packed last, so it ends at the top. An empty queue has no place of its own to read:
        // its `queue_at` stays 0 until the caller puts its first item in.
        let start = usize::from(self.queues.top) - length;
        let placed = usize::from(self.units[crate::map::index(index)].queue_at);
        assert!(length == 0 || placed == start, "packed last");
        assert!(usize::from(self.queues.top) < ITEMS_MAX, "room for one more");
        start
    }

    /// Packs every queue to the arena's bottom in the order they lie, unit `last`'s moved to
    /// the top. A place's owner names a queue still there when that unit's queue starts at it.
    fn pack_queues(&mut self, last: u32) {
        let unit = self.units[crate::map::index(last)];
        let (start, length) = (usize::from(unit.queue_at), usize::from(unit.queue_length));
        let mut kept = [Item::Empty; QUEUE_MAX];
        kept[..length].copy_from_slice(&self.queues.items[start..start + length]);
        let (end, mut cell, mut top) = (usize::from(self.queues.top), 0usize, 0usize);
        for _ in 0..ITEMS_MAX {
            if cell >= end {
                break;
            }
            let owner = self.queues.owners[cell];
            let found = self
                .units
                .get(crate::map::index(owner))
                .filter(|u| owner != last && owner < self.unit_count && u.queue_length > 0);
            let Some(found) = found.filter(|u| usize::from(u.queue_at) == cell) else {
                cell += 1;
                continue;
            };
            let moved = usize::from(found.queue_length);
            self.queues.items.copy_within(cell..cell + moved, top);
            self.queues.owners[top] = self.queues.owners[cell];
            self.units[crate::map::index(owner)].queue_at = u16::try_from(top).expect("bounded");
            (top, cell) = (top + moved, cell + moved);
        }
        self.queues.items[top..top + length].copy_from_slice(&kept[..length]);
        self.queues.owners[top] = last;
        if length > 0 {
            self.units[crate::map::index(last)].queue_at = u16::try_from(top).expect("bounded");
        }
        self.queues.top = u16::try_from(top + length).expect("bounded");
        assert_eq!(self.queues.top, self.queues.held, "packed: nothing unused below the top");
        assert!(top + length < ITEMS_MAX, "room left, as the caller checked");
    }

    /// Takes the item at place `at` out of unit `index`'s queue, the rest moving up.
    pub(crate) fn queue_remove(&mut self, index: u32, at: usize) -> Item {
        let unit = self.units[crate::map::index(index)];
        let (start, length) = (usize::from(unit.queue_at), usize::from(unit.queue_length));
        assert!(at < length, "an item of the queue");
        let unit_owner = unit.owner;
        let items = &mut self.queues.items;
        let taken = items[start + at];
        items.copy_within(start + at + 1..start + length, start + at);
        if start + length == usize::from(self.queues.top) {
            self.queues.top -= 1;
        }
        self.queues.held -= 1;
        let unit = &mut self.units[crate::map::index(index)];
        unit.queue_length -= 1;
        if unit.queue_length == 0 {
            unit.queue_at = 0;
        }
        self.limit_uncounted(unit_owner);
        assert!(taken != Item::Empty, "an item taken");
        assert_eq!(usize::from(self.units[crate::map::index(index)].queue_length), length - 1);
        taken
    }

    /// Replaces the item at place `at` of unit `index`'s queue.
    pub(crate) fn queue_set(&mut self, index: u32, at: usize, item: Item) {
        let unit = self.units[crate::map::index(index)];
        assert!(at < usize::from(unit.queue_length), "an item of the queue");
        assert!(item != Item::Empty, "an item");
        self.queues.items[usize::from(unit.queue_at) + at] = item;
        assert_eq!(self.queue(&self.units[crate::map::index(index)])[at], item);
    }

    /// Empties unit `index`'s queue.
    pub(crate) fn queue_clear(&mut self, index: u32) {
        let unit = self.units[crate::map::index(index)];
        let (start, length) = (unit.queue_at, unit.queue_length);
        if length > 0 && start + length == self.queues.top {
            self.queues.top = start;
        }
        self.queues.held -= length;
        let unit = &mut self.units[crate::map::index(index)];
        (unit.queue_at, unit.queue_length) = (0, 0);
        let owner = unit.owner;
        self.limit_uncounted(owner);
        assert!(self.queues.held <= self.queues.top, "the rest still held");
        assert_eq!(self.units[crate::map::index(index)].queue_length, 0, "emptied");
    }

    /// The queue of producer `index` as its kill leaves it: cleared
    /// (`World::clear_production_queue`), but for a unit in production. `ClearProductionQueue`
    /// (005e94c1) reads the item (`+0x25c`) and never empties it, nor its timer (`+0x27c`), and
    /// no dead building's update counts it down (00624e1a asks for hit points). So it stands
    /// until the body is deleted (`Invalidate` 005e91c3), and the unit manager goes on counting
    /// it ([`World::items_coming`]). A research there is only read by its tech's object, which
    /// it has none of, so it is not kept.
    pub(crate) fn ruin_keeps_production(&mut self, index: u32) {
        let unit = self.units[crate::map::index(index)];
        assert!(!unit.alive, "a producer killed");
        let front = self.queue(&unit).first().copied();
        self.clear_production_queue(index);
        let kept =
            front.filter(|item| unit.production_milliseconds > 0 && matches!(item, Item::Unit(_)));
        let Some(item) = kept else { return };
        self.queue_insert(index, 0, item);
        self.units[crate::map::index(index)].production_milliseconds = unit.production_milliseconds;
    }

    /// Body `index` is deleted: the item in production it still held goes (`Invalidate`
    /// 005e91c3 sets `+0x25c` to none).
    pub(crate) fn ruin_production_goes(&mut self, index: u32) {
        let unit = self.units[crate::map::index(index)];
        assert!(!unit.alive, "only the dead are deleted");
        // One a load stranded that no computer player came to settle still has all of it.
        if usize::from(unit.queue_length) > usize::from(unit.production_milliseconds != 0) {
            self.clear_production_queue(index);
            return;
        }
        if unit.queue_length == 0 || unit.production_milliseconds == 0 {
            return;
        }
        self.queue_remove(index, 0);
        self.units[crate::map::index(index)].production_milliseconds = 0;
        assert!(self.units[crate::map::index(index)].queue_length < unit.queue_length);
    }

    /// What `EECPUnitManager::GatherUnits` (0048f18f) finds in production and waiting at
    /// `player`'s buildings (0048f2ad to 0048f39c). It walks the player's own list (`+0x450`)
    /// and never asks whether a building stands: a body on it still shows the unit it was
    /// making as it died. A building made anew or given away this tick is not on the list yet,
    /// but the one it was is, killed, for the player it was of: so of its queue only the item
    /// that was in production shows.
    pub(crate) fn items_coming(&self, player: u8) -> impl Iterator<Item = Item> {
        assert!(player != 0, "the world trains nothing");
        self.owner_nodes(player).flat_map(|node| {
            let (queue, begun): (&[Item], Option<u16>) = match self.listed_point(node) {
                Some(entry) => (&[], self.unit_swaps.making(entry.id)),
                None => (self.queue(&self.units[crate::map::index(node)]), None),
            };
            assert!(queue.is_empty() || begun.is_none(), "one or the other");
            queue.iter().copied().chain(begun.map(Item::Unit))
        })
    }

    /// The class of the unit that unit `index` has in production (`+0x25c`), if any.
    pub(crate) fn unit_in_production(&self, index: u32) -> Option<u16> {
        assert!(index < self.unit_count, "a unit of the table");
        let unit = &self.units[crate::map::index(index)];
        match self.queue(unit).first() {
            Some(Item::Unit(class)) if unit.production_milliseconds > 0 => Some(*class),
            _ => None,
        }
    }

    /// Building `index` was made anew as another class in play. Its new unit takes over the item
    /// in production uncounted (`CopyFrom` 005e979b through `SetCurrentProduction` 005f077c),
    /// and the old one's `Invalidate` (005e91c3) takes it off the player's count of limited
    /// units (`+0xb28`): so while a Town Center made a Capitol goes on with a hero, another may
    /// be queued.
    pub(crate) fn uncount_production(&mut self, index: u32) {
        let unit = self.units[crate::map::index(index)];
        let Some(Item::Unit(class)) = self.queue(&unit).first().copied() else { return };
        let kind = self.rules.classes[usize::from(class)].unit_kind;
        if unit.production_milliseconds <= 0 || kind != crate::units::LIMITED_UNIT_KIND {
            return;
        }
        let uncounted = &mut self.queues.uncounted[usize::from(unit.owner)];
        *uncounted = uncounted.saturating_add(1);
        self.limit_uncounted(unit.owner);
        assert!(unit.alive, "the new building stands");
        assert!(unit.queue_length > 0, "with its item");
    }

    /// The limited units in production `player`'s count has lost.
    pub(crate) fn uncounted(&self, player: u8) -> u32 {
        let uncounted = u32::from(self.queues.uncounted[usize::from(player)]);
        assert!(uncounted <= u32::from(self.queues.held), "items of the queues");
        uncounted
    }

    /// A refund or a cleared queue opened the node of tech `position` for `player` (its "may be
    /// queued" byte `+0x1d`: 005e94c1, 005ef6a7, 005ef738). One in no queue and never shut is
    /// open by the port's own rule (`World::research_queued`), so only the others are noted: a
    /// research another building works on still, as a Capitol does on what the Town Center it
    /// was had in production, or one done or dropped meanwhile.
    pub(crate) fn research_reopened(&mut self, player: u8, position: u16) {
        assert!(usize::from(position) < self.rules.techs.len(), "a tech of the rules");
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player slot");
        if self.research_queued(player, position) {
            let word = &mut self.queues.reopened[usize::from(player)][usize::from(position) / 64];
            *word |= 1 << (position % 64);
        }
    }

    /// Whether tech `position` may be queued again though queued or done.
    pub(crate) fn research_open_again(&self, player: u8, position: u16) -> bool {
        assert!(usize::from(position) < self.rules.techs.len(), "a tech of the rules");
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player slot");
        let word = self.queues.reopened[usize::from(player)][usize::from(position) / 64];
        word >> (position % 64) & 1 == 1
    }

    /// Tech `position` was queued for `player`, which shuts its node (005e8908).
    pub(crate) fn research_shut(&mut self, player: u8, position: u16) {
        let word = &mut self.queues.reopened[usize::from(player)][usize::from(position) / 64];
        *word &= !(1 << (position % 64));
        assert!(!self.research_open_again(player, position), "shut");
        assert!(self.research_queued(player, position), "by its queue");
    }

    /// After an item left one of `player`'s queues: the original's count goes down by one for a
    /// limited unit but never below 0, so it has lost no more than the queues hold.
    fn limit_uncounted(&mut self, player: u8) {
        if self.queues.uncounted[usize::from(player)] == 0 {
            return;
        }
        let mut held = 0u8;
        for unit in self.owned_living(player) {
            for item in self.queue(unit) {
                let Item::Unit(class) = *item else { continue };
                let kind = self.rules.classes[usize::from(class)].unit_kind;
                held = held.saturating_add(u8::from(kind == crate::units::LIMITED_UNIT_KIND));
            }
        }
        let uncounted = &mut self.queues.uncounted[usize::from(player)];
        *uncounted = (*uncounted).min(held);
        assert!(*uncounted <= held, "items of the queues");
        assert!(u16::from(*uncounted) <= self.queues.held, "items of the arena");
    }

    /// Gives unit `index`, which holds no queue, the `items` a save read for it. The caller
    /// checked that the items fit, as the load's edge does.
    pub(crate) fn queue_restore(&mut self, index: u32, items: &[Item]) {
        assert!(items.len() <= QUEUE_MAX, "the edge refused a longer queue");
        assert_eq!(self.units[crate::map::index(index)].queue_length, 0, "no queue yet");
        for (at, item) in items.iter().enumerate() {
            self.queue_insert(index, at, *item);
        }
        assert_eq!(self.queue(&self.units[crate::map::index(index)]), items, "restored");
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use crate::units::Item;
    use crate::world::tests::Fixture;
    use std::vec::Vec;

    /// Three buildings' queues grow in turn, each moving to the top, until the arena is
    /// packed; every queue keeps its items in order through the moves and the packing, taking
    /// from the front and clearing give items back, and a full queue is whole.
    #[test]
    fn queues_keep_their_items_through_moves_and_packing() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(5);
        let ids: Vec<u32> =
            (0..3u8).map(|i| world.spawn(1, 4, 2.5 + f32::from(i), 3.5, None).unwrap()).collect();
        let index: Vec<u32> = ids.iter().map(|id| world.index_of(*id).unwrap()).collect();
        let mut expected: [Vec<Item>; 3] = [Vec::new(), Vec::new(), Vec::new()];
        let mut packed = false;
        for round in 0..super::ITEMS_MAX {
            let which = round % 3;
            if expected[which].len() == super::QUEUE_MAX - 1 {
                world.queue_remove(index[which], 0);
                expected[which].remove(0);
            }
            let item = Item::Unit(u16::try_from(round % 7).unwrap());
            let top = world.queues.top;
            world.queue_insert(index[which], expected[which].len(), item);
            expected[which].push(item);
            packed |= world.queues.top < top;
            for (at, id) in ids.iter().enumerate() {
                assert_eq!(world.queue(world.unit(*id).unwrap()), &expected[at][..], "in order");
            }
        }
        assert!(packed, "the arena was packed on the way");
        let total = expected.iter().map(Vec::len).sum::<usize>();
        assert_eq!(world.queued_items() as usize, total, "the items held");
        world.queue_clear(index[1]);
        assert_eq!(world.queued_items() as usize, total - expected[1].len());
        assert!(world.queue(world.unit(ids[1]).unwrap()).is_empty(), "cleared");
        while expected[0].len() < super::QUEUE_MAX {
            world.queue_insert(index[0], 0, Item::Research(1));
            expected[0].insert(0, Item::Research(1));
        }
        assert_eq!(world.queue(world.unit(ids[0]).unwrap()), &expected[0][..]);
    }

    /// An item past a building's most stops the game: the original's vector takes it
    /// (`StartTrainingOrResearch_005e8908`).
    #[test]
    #[should_panic(expected = "queue is full: 4096 of 4096, 4096 of 16384 in all")]
    fn an_item_past_a_buildings_most_stops_the_game() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(5);
        let hall = world.spawn(1, 4, 5.5, 5.5, None).unwrap();
        let index = world.index_of(hall).unwrap();
        for at in 0..=super::QUEUE_MAX {
            world.queue_insert(index, at, Item::Unit(3));
        }
    }

    /// So does one past what all buildings hold together.
    #[test]
    #[should_panic(expected = "queue is full: 0 of 4096, 16384 of 16384 in all")]
    fn an_item_past_all_buildings_most_stops_the_game() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(5);
        for _ in 0..=super::ITEMS_MAX / super::QUEUE_MAX {
            let hall = world.spawn(1, 4, 5.5, 5.5, None).unwrap();
            let index = world.index_of(hall).unwrap();
            for at in 0..super::QUEUE_MAX {
                world.queue_insert(index, at, Item::Unit(3));
            }
        }
    }

    /// A person's orders queue more units at one Capitol than a byte counts, as in mixed game
    /// 5065, where NeoEE had taken 297 by tick 8,554: each is paid for and waits
    /// (`StartTrainingOrResearch_005e8908` tests no length), and a save keeps them all, the
    /// lengths about a byte's end too.
    #[test]
    fn a_queue_grows_past_a_byte_and_is_saved() {
        for wanted in [254u16, 255, 256, 300] {
            let mut fixture = Fixture::new();
            let mut world = fixture.world(5);
            world.set_stockpile(1, [0, 0, 100_000, 0, 0, 0, 0]);
            let hall = world.spawn(1, 4, 5.5, 5.5, None).unwrap();
            for _ in 0..wanted {
                world.order_train(1, hall, 2);
            }
            let held = world.unit(hall).unwrap().queue_length;
            assert_eq!(held, wanted, "every one is taken");
            let paid = 100_000 - i32::from(wanted) * 10;
            assert_eq!(world.player(1).unwrap().stockpile[2], paid, "and paid for");
            let mut bytes = std::vec![0u8; 1 << 22];
            let length = crate::save::save(&world, &mut bytes).unwrap() as usize;
            let mut fixture = Fixture::new();
            let mut loaded = fixture.world(5);
            crate::save::load(&mut loaded, &bytes[..length]).unwrap();
            let after = loaded.unit(hall).unwrap();
            assert_eq!(loaded.queue(after), world.queue(world.unit(hall).unwrap()), "kept");
            assert_eq!(loaded.checksum(), world.checksum(), "the same world");
        }
    }

    /// An empty queue takes its first item at the moment the arena is full, so that it is the
    /// one that packs it: the item is placed past the others' and theirs are kept. This stopped
    /// a game of eight computers on 2026-12-20.
    #[test]
    fn an_empty_queue_packs_a_full_arena() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(5);
        let ids: Vec<u32> =
            (0..3u8).map(|i| world.spawn(1, 4, 2.5 + f32::from(i), 3.5, None).unwrap()).collect();
        let index: Vec<u32> = ids.iter().map(|id| world.index_of(*id).unwrap()).collect();
        // Two queues grow in turn, each moving past the other, until no place is left on top.
        let mut turn = 0;
        while usize::from(world.queues.top) < super::ITEMS_MAX {
            let which = index[turn % 2];
            if usize::from(world.units[crate::map::index(which)].queue_length) == 100 {
                world.queue_remove(which, 0);
            }
            let length = usize::from(world.units[crate::map::index(which)].queue_length);
            let room = super::ITEMS_MAX - usize::from(world.queues.top);
            if length >= room {
                // The last places, filled without a packing.
                world.queues.top = u16::try_from(super::ITEMS_MAX).unwrap();
                break;
            }
            world.queue_insert(which, length, Item::Unit(3));
            turn += 1;
            assert!(turn < 2 * super::ITEMS_MAX, "the arena fills");
        }
        let before: Vec<Vec<Item>> =
            ids.iter().map(|id| world.queue(world.unit(*id).unwrap()).to_vec()).collect();
        assert!(before[2].is_empty(), "the third has asked for nothing");
        world.queue_insert(index[2], 0, Item::Research(1));
        assert_eq!(world.queue(world.unit(ids[2]).unwrap()), &[Item::Research(1)]);
        for at in 0..2 {
            assert_eq!(world.queue(world.unit(ids[at]).unwrap()), &before[at][..], "kept");
        }
        assert_eq!(world.queues.top, world.queues.held, "packed");
    }
}
