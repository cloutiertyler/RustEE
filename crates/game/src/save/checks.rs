//! What a load refuses that the world itself would otherwise refuse only as the writing pass
//! fills it in: each unit on its owner's list once and only there, the path points' entries,
//! each bucket's nodes together, the world's list of complex units and the projectiles'
//! places, and the commands waiting. `save::load` reads a save twice, first without touching
//! the world, so that a bad save leaves the world as it was; these checks keep that promise for
//! the refusals that used to be the world's (`World::list_append`, `list_append_point`,
//! `owner_lists_hold`, `UnitList::append`, `set_free_places`, `is_linked`, `Queue::insert`),
//! by asking the same questions of what the save has said so far.

use super::LoadError;
use crate::command::PENDING_COMMANDS_MAX;
use crate::owner_lists::{BUCKETS, POINT_NODE, POINTS_LISTED_MAX};
use crate::unit_list::PROJECTILE_PLACES;
use crate::units::UNIT_COUNT_MAX;
use crate::world::PLAYER_COUNT_MAX;

/// A unit slot that the save says is deleted, in place of an owner.
const DELETED: u8 = u8::MAX;
/// The world's list's slots: the unit table's, then the projectiles' places (`crate::unit_list`).
const SLOTS_ALL: usize = UNIT_COUNT_MAX as usize + PROJECTILE_PLACES;
const WORDS_ALL: usize = SLOTS_ALL.div_ceil(64);
/// A player's list holds no bucket yet.
const NO_BUCKET: u8 = u8::MAX;

const _: () = assert!(PLAYER_COUNT_MAX < DELETED as usize, "an owner is never the mark");
const _: () = assert!(BUCKETS <= 128 && BUCKETS < NO_BUCKET as usize, "a bucket fits the masks");

/// The facts the checks keep while the save is read.
pub(super) struct Checks {
    /// The save's tick, which every waiting command must not precede.
    tick: u32,
    /// The orders of the commands read, `(tick, player, sequence)`.
    orders: [(u32, u8, u32); PENDING_COMMANDS_MAX],
    order_count: usize,
    /// Each unit slot's owner as the save gives it, or [`DELETED`].
    owners: [u8; UNIT_COUNT_MAX as usize],
    units: u32,
    undeleted: u32,
    /// The unit slots on a player's list, and the path points' entries taken.
    listed: [u64; UNIT_COUNT_MAX as usize / 64],
    listed_count: u32,
    points: [u64; POINTS_LISTED_MAX.div_ceil(64)],
    /// Each player's bucket being listed, and the buckets already left behind.
    bucket: [u8; PLAYER_COUNT_MAX],
    closed: [u128; PLAYER_COUNT_MAX],
    /// The slots on the world's list, and how many of them are projectiles' places.
    linked: [u64; WORDS_ALL],
    pub(super) projectiles: u32,
    /// The places for projectiles the build that saved says it had (version 347).
    pub(super) places_stated: u32,
    /// The towns' patrol points the save holds.
    pub(super) town_points: u16,
    /// The points of the players' own patrol groups.
    pub(super) patrol_points: u32,
}

/// Whether bit `at` of `words` is set; sets it, and says whether it was.
fn take(words: &mut [u64], at: usize) -> bool {
    let (word, bit) = (at / 64, at % 64);
    assert!(word < words.len(), "a bit of the set");
    let was = words[word] >> bit & 1 == 1;
    words[word] |= 1 << bit;
    was
}

fn is_set(words: &[u64], at: usize) -> bool {
    assert!(at / 64 < words.len(), "a bit of the set");
    words[at / 64] >> (at % 64) & 1 == 1
}

impl Checks {
    /// The checks of a save, with nothing read yet.
    #[allow(clippy::large_stack_arrays, reason = "made once a load, as the reader's companion")]
    pub(super) fn new() -> Checks {
        let checks = Checks {
            tick: 0,
            orders: [(0, 0, 0); PENDING_COMMANDS_MAX],
            order_count: 0,
            owners: [DELETED; UNIT_COUNT_MAX as usize],
            units: 0,
            undeleted: 0,
            listed: [0; UNIT_COUNT_MAX as usize / 64],
            listed_count: 0,
            points: [0; POINTS_LISTED_MAX.div_ceil(64)],
            bucket: [NO_BUCKET; PLAYER_COUNT_MAX],
            closed: [0; PLAYER_COUNT_MAX],
            linked: [0; WORDS_ALL],
            projectiles: 0,
            places_stated: 0,
            town_points: 0,
            patrol_points: 0,
        };
        assert_eq!(checks.order_count, 0, "no command yet");
        assert_eq!(checks.units, 0, "no unit yet");
        checks
    }

    /// The save's tick, read before anything the checks ask of.
    pub(super) fn saved_tick(&mut self, tick: u32) {
        assert_eq!(self.order_count, 0, "before the commands");
        self.tick = tick;
    }

    /// A waiting command (`Queue::insert`): not before the save's tick, of a player slot, and
    /// not one already read.
    pub(super) fn command(&mut self, order: (u32, u8, u32)) -> Result<(), LoadError> {
        let (tick, player, _) = order;
        let seen = self.orders[..self.order_count].contains(&order);
        let full = self.order_count == PENDING_COMMANDS_MAX;
        if tick < self.tick || usize::from(player) >= PLAYER_COUNT_MAX || seen || full {
            return Err(LoadError::Malformed);
        }
        self.orders[self.order_count] = order;
        self.order_count += 1;
        assert!(self.order_count <= PENDING_COMMANDS_MAX, "a bounded queue");
        Ok(())
    }

    /// Unit slot `index`, the next of the table, owned by `owner` unless `deleted`.
    pub(super) fn unit(&mut self, index: u32, owner: u8, deleted: bool) {
        assert_eq!(index, self.units, "the table in order");
        assert!(index < UNIT_COUNT_MAX, "a slot of the table");
        self.owners[crate::map::index(index)] = if deleted { DELETED } else { owner };
        self.undeleted += u32::from(!deleted);
        self.units += 1;
    }

    /// Unit slot `index` on `player`'s list in `bucket` (`World::list_append`): its owner's,
    /// not deleted, not listed yet.
    pub(super) fn owner_unit(&mut self, player: u8, index: u32, bucket: u32) -> bool {
        if index >= self.units || self.owners[crate::map::index(index)] != player {
            return false;
        }
        if take(&mut self.listed, crate::map::index(index)) || !self.run(player, bucket) {
            return false;
        }
        self.listed_count += 1;
        assert!(self.listed_count <= self.undeleted, "only units not deleted");
        true
    }

    /// A path point of `id` at `node` on `player`'s list in `bucket`
    /// (`World::list_append_point`): an id of the player's, an entry of the table not taken.
    pub(super) fn owner_point(&mut self, player: u8, node: u32, (id, bucket): (u32, u32)) -> bool {
        if id >> 24 != u32::from(player) || node < POINT_NODE {
            return false;
        }
        let entry = crate::map::index(node - POINT_NODE);
        if entry >= POINTS_LISTED_MAX || take(&mut self.points, entry) {
            return false;
        }
        let run = self.run(player, bucket);
        assert!(is_set(&self.points, entry), "the entry taken");
        run
    }

    /// `player`'s list goes on in `bucket`: a bucket of the table, and one whose nodes all
    /// stand together (`World::owner_lists_hold`): never one the list has left.
    fn run(&mut self, player: u8, bucket: u32) -> bool {
        let at = usize::from(player);
        assert!(at < PLAYER_COUNT_MAX, "a player slot");
        let Some(bucket) = u8::try_from(bucket).ok().filter(|b| usize::from(*b) < BUCKETS) else {
            return false;
        };
        let current = self.bucket[at];
        if current == bucket {
            return true;
        }
        if self.closed[at] >> bucket & 1 == 1 {
            return false;
        }
        if current != NO_BUCKET {
            self.closed[at] |= 1 << current;
        }
        self.bucket[at] = bucket;
        assert_eq!(self.closed[at] >> bucket & 1, 0, "a bucket still open");
        true
    }

    /// Every unit not deleted is on its owner's list (`World::owner_lists_hold`).
    pub(super) fn lists_hold(&self) -> bool {
        assert!(self.listed_count <= self.undeleted, "only units not deleted are listed");
        self.listed_count == self.undeleted
    }

    /// `slot` joins the world's list (`UnitList::append`): a slot of the list, not on it yet.
    pub(super) fn list_slot(&mut self, slot: u32) -> bool {
        let at = crate::map::index(slot);
        if at >= SLOTS_ALL || take(&mut self.linked, at) {
            return false;
        }
        self.projectiles += u32::from(slot >= UNIT_COUNT_MAX);
        assert!(crate::map::index(self.projectiles) <= PROJECTILE_PLACES, "a place each");
        true
    }

    /// The free projectiles' places (`UnitList::set_free_places`): exactly the places off the
    /// list, each once.
    pub(super) fn free_places(&self, places: &[u16]) -> bool {
        let whole = places.len() + crate::map::index(self.projectiles) == PROJECTILE_PLACES;
        #[allow(clippy::large_stack_arrays, reason = "a fixed-capacity list, no allocation")]
        let mut seen = [false; PROJECTILE_PLACES];
        let mut fresh = |place: usize| !core::mem::replace(&mut seen[place], true);
        let off = |place: usize| !is_set(&self.linked, crate::map::index(UNIT_COUNT_MAX) + place);
        let each = places
            .iter()
            .map(|p| usize::from(*p))
            .all(|place| place < PROJECTILE_PLACES && off(place) && fresh(place));
        assert!(places.len() <= PROJECTILE_PLACES || !whole, "no more places than there are");
        whole && each
    }

    /// A projectile's place and 1 (or 0 for none) is on the world's list
    /// (`UnitList::is_linked`).
    pub(super) fn place_listed(&self, place_and_one: u16) -> bool {
        if place_and_one == 0 {
            return true;
        }
        let place = usize::from(place_and_one - 1);
        assert!(place < PROJECTILE_PLACES, "checked by the reader");
        is_set(&self.linked, crate::map::index(UNIT_COUNT_MAX) + place)
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::Checks;
    use crate::command::{Action, Command};
    use crate::world::tests::Fixture;

    /// A save whose two waiting commands share an order passed the dry run, which never asked
    /// the queue, and was refused by the writing pass after the counters, the players and the
    /// rest had been written. Now it is refused before the world changes: the world it was
    /// loaded into still equals one never loaded into, field by field.
    #[test]
    fn a_save_refused_leaves_the_world_as_it_was() {
        let bytes = two_of_one_command();
        let (mut untouched, mut target) = (Fixture::sized(24), Fixture::sized(24));
        (untouched.players, target.players) = (3, 3);
        let (untouched, mut loaded) = (untouched.world(5), target.world(5));
        assert_eq!(crate::save::load(&mut loaded, &bytes), Err(crate::save::LoadError::Malformed));
        let mut changed = std::vec::Vec::new();
        crate::save::compare::differences(&untouched, &loaded, &mut |f, _| changed.push(f));
        assert!(changed.is_empty(), "the world as it was: {changed:?}");
    }

    /// A save whose second command has the first one's number.
    // In a frame of its own: the test's would otherwise hold this world beside its two.
    #[inline(never)]
    fn two_of_one_command() -> std::vec::Vec<u8> {
        let (first, second) = (0x5a5a_1234u32, 0x5a5a_5678u32);
        let mut fixture = Fixture::sized(24);
        fixture.players = 3;
        let mut world = fixture.world(5);
        world.spawn(1, 1, 12.5, 12.5, None).unwrap();
        world.step();
        for sequence in [first, second] {
            let command = Command { tick: 9, player: 1, sequence, action: Action::Resign };
            world.submit(command).unwrap();
        }
        let mut bytes = std::vec![0u8; 1 << 21];
        let length = crate::save::save(&world, &mut bytes).unwrap() as usize;
        bytes.truncate(length);
        let marker = second.to_le_bytes();
        let at = bytes.windows(4).position(|w| w == marker).expect("the second command");
        bytes[at..at + 4].copy_from_slice(&first.to_le_bytes());
        bytes
    }

    /// The checks ask what the world's own refusals ask: a unit on its owner's list once, a
    /// bucket's nodes together, every unit not deleted listed, the world's list's slots once,
    /// the free places exactly the rest, a command once and not before the save's tick.
    #[test]
    fn the_checks_refuse_what_the_world_refused() {
        let mut checks = Checks::new();
        checks.saved_tick(10);
        assert!(checks.command((9, 1, 0)).is_err(), "before the save's tick");
        assert!(checks.command((10, 1, 0)).is_ok());
        assert!(checks.command((10, 1, 0)).is_err(), "twice");
        assert!(checks.command((10, 17, 1)).is_err(), "no such player");
        checks.unit(0, 1, false);
        checks.unit(1, 1, false);
        checks.unit(2, 2, true);
        checks.unit(3, 1, false);
        assert!(!checks.owner_unit(2, 0, 0), "another player's unit");
        assert!(!checks.owner_unit(2, 2, 0), "a deleted unit");
        assert!(checks.owner_unit(1, 0, 5));
        assert!(!checks.owner_unit(1, 0, 5), "listed twice");
        assert!(checks.owner_unit(1, 1, 6));
        assert!(!checks.lists_hold(), "unit 3 is on no list");
        assert!(!checks.owner_unit(1, 3, 5), "bucket 5 was left behind");
        let mut fresh = Checks::new();
        fresh.unit(0, 1, false);
        assert!(fresh.owner_unit(1, 0, 3) && fresh.lists_hold());
        assert!(checks.list_slot(0) && !checks.list_slot(0), "a slot of the list once");
        let place = crate::units::UNIT_COUNT_MAX;
        assert!(checks.list_slot(place) && checks.place_listed(1) && !checks.place_listed(2));
        let rest: std::vec::Vec<u16> =
            (1..u16::try_from(crate::unit_list::PROJECTILE_PLACES).unwrap()).collect();
        assert!(checks.free_places(&rest), "every place but the one listed");
        assert!(!checks.free_places(&rest[1..]), "one missing");
        let mut twice = rest.clone();
        twice[0] = 0;
        assert!(!checks.free_places(&twice), "the listed place given free");
    }
}
