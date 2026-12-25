//! Herds of wild animals (`EEHerd`, `Empire Earth\AI Thread\EEHerd.cpp`; `notes/herds.md`):
//! the world's animals of one kind gathered into groups that roam a rectangle round them,
//! breed, grow and, for the predators, hunt. Every herd draws from the synchronized generator
//! as it forms and as it updates, so herds are part of the checksum's history even when nothing
//! is near them.
//!
//! **What an animal is** (`IsHerdAnimal_0049e237`): a unit whose class is of family 17 or 18
//! with a `dbanimals` record for its object (`EEAnimal::Find` 004cfad2), standing on the map.
//! The class's animal kind (`class+0x5d0`) is that record's index.
//!
//! **Forming** (`EEPlayer::AssignHerds` 005560c3 as the editor plays a map, and the player's
//! unit-added hook 0055c315 in play): an animal not yet in a herd joins one through
//! `JoinOrCreateHerd_00554bfd` ([`World::join_herd`]); the herds that would take it are
//! gathered from the player's list's back, one taking it by chance (`FUN_005531c2`) when
//! several would and the animal has no mother among them; with none, a new herd is made
//! (`EEHerd::EEHerd_0049c73c`, two draws) and takes it (`FUN_0049c882`, one draw for the
//! member's next wander and, when the herd's point set is rebuilt, one for its roaming margin
//! in `EEHerd::AddPoint` 0049d502).
//!
//! **Updating** (`EEPlayer::UpdateUpkeep` 0055c802 over the player's herds from the back, each
//! when due and active, `EEPlayer::UpdateTimedEvents_0049e158`): young animals grow
//! (`GrowHerdAnimal_0049df8a`), then the herd's state runs and says when it is next due. The
//! calm state (`FUN_0049f5ef`) sends idle members wandering inside the roaming rectangle
//! (`FUN_0049d5f7`), and draws the predators' timers.
//!
//! **Leaving** (`EEPlayer::RemoveUnitFromHerd` 00559cfa from `EEPlayer::OnUnitKilled`
//! 0055c397): a dying member leaves its herd (`EEHerd::RemoveUnit_0049e57f`); the last one
//! empties the herd's point set (with the margin's draw) and the herd is deleted.
//!
//! Stand-ins, each marked in place: a member's own herd state (its size factor `+0x240`, next
//! wander `+0x310`, next growth `+0x314` and mother `+0x1e4`) lives in the herd's member record
//! rather than on the unit; the wander goal walks to its tile rather than the tile plus the
//! drawn fraction; the stalkers' states (2, 3) are in `crate::stalking`, while the dolphins' and
//! sharks' (7, 9) and the retreat from a threat are not ported yet; leaving the map (10) is
//! `crate::herd_leaving`'s.

use crate::units::Unit;
use crate::world::World;
use rts_engine::scalar::X87;

/// Animal records a world keeps (`dbanimals` holds 14).
pub const ANIMALS_MAX: usize = 32;
/// Herds a world keeps at most, every player's together **[port]**: the original's lists grow
/// (`EEPlayer+0x7e0`), so one more stops the game, and a file with more is refused.
pub const HERDS_MAX: usize = 1024;
/// Members one herd holds at most: the data's largest herd size (`herd_size_maximum`), past
/// which no herd takes a member, born or joining.
pub const MEMBERS_MAX: usize = 8;
/// Animals the start's assignment takes at a time; it goes on until none is left.
const CANDIDATES_MAX: usize = 1024;
/// No unit (an id).
pub const NO_UNIT: u32 = u32::MAX;

/// The two animal families (`class+0x4c4`): land and sea animals, and air animals.
const ANIMAL_FAMILIES: [i32; 2] = [0x11, 0x12];
/// A rectangle narrower than this on both axes is rebuilt as members join (`FUN_0049c882`,
/// `EEHerd::AddPoint`).
const ROAM_SMALL: i32 = 5;
/// Random tiles a wanderer tries (`FUN_0049d5f7`), and a calf beside its mother.
const WANDER_TRIES: u32 = 15;
const CALF_TRIES: u32 = 5;
/// The fraction of its tile a wander point takes on each axis (`DAT_0082780c`, `DAT_00827b34`).
const POINT_LOW: f32 = 0.01;
const POINT_HIGH: f32 = 0.99;
/// The size factor of a grown animal (`DAT_008254dc`), and the size past which a calf picks
/// its own spot beside its wandering mother (`DAT_00827b30`).
pub const GROWN: f32 = 1.0;
const CALF_ROAMS: f32 = 0.79;
/// The chance a predator's timer starts a hunt (`DAT_008254d8`).
const HUNT_CHANCE: f32 = 0.45;
/// The animal kinds (record indexes) that hunt in states 7 and 9: the dolphin and the shark.
const STALKS_IN_STATE_7: i32 = 11;
const HUNTS_IN_STATE_9: i32 = 10;
/// The actions a member wanders from: Idle, and Circle for the birds.
const WANDERS_FROM: [u16; 2] = [crate::behavior::action::IDLE, 1008];
/// The herd's states (`+0xc4`).
pub const CALM: u8 = 0;
pub const KILLED: u8 = 11;
/// The milliseconds every state but the alert waits before the herd is next due.
const DUE_AFTER: u32 = 1000;

const _: () = assert!(MEMBERS_MAX <= u8::MAX as usize, "a count fits a byte");
const _: () = assert!(HERDS_MAX <= u16::MAX as usize, "a count fits a word");
const _: () = assert!(POINT_LOW < POINT_HIGH, "a range inside the tile");

/// One `dbanimals` record as the herds read it (`EEAnimal`, loaded by `FUN_004cf22e`), times
/// in game milliseconds as the loader stores them.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Animal {
    /// The record's index (`+0x3c`), which a class's animal kind names, and its object.
    pub index: i32,
    pub object: i32,
    /// The herd size drawn when a herd is made (`+0x40`, `+0x44`).
    pub size_minimum: i32,
    pub size_maximum: i32,
    /// Whether herds of it breed (`+0x85`), and the draw's range of the next birth (`+0x48`,
    /// `+0x4c`).
    pub breeds: bool,
    pub breed_minimum: i32,
    pub breed_maximum: i32,
    /// The predators' timers (`+0x50`, `+0x54`).
    pub hunt_minimum: i32,
    pub hunt_maximum: i32,
    /// The roaming margin round the herd's points (`+0x58`, `+0x5c`, tiles).
    pub roam_minimum: i32,
    pub roam_maximum: i32,
    /// A member's wait between wanders (`+0x60`, `+0x64`).
    pub wander_minimum: i32,
    pub wander_maximum: i32,
    /// Stalks other kinds' herds (`+0x86`).
    pub hunts_herds: bool,
    /// The stalker's timer (`+0x78`, `+0x7c`).
    pub stalk_minimum: i32,
    pub stalk_maximum: i32,
    /// The calm after a stalker's prey dies (`+0x70`, `+0x74`): the next stalk check, as a
    /// time of the game rather than after it (`FUN_0049f4fb`).
    pub calm_minimum: i32,
    pub calm_maximum: i32,
    /// A calf's size at birth (`+0x30`), each growth step (`+0x34`) and the wait between
    /// steps (`+0x6c`).
    pub newborn_size: f32,
    pub growth: f32,
    pub growth_milliseconds: i32,
    /// How far, in tiles, an animal may stand from a herd's points to join it (`+0x68`).
    pub join_distance: i32,
    /// The script's answers for its members: HasParentalVengance (`+0x80`), HasGroupAttack
    /// (`+0x81`) and HasGroupFlee (`+0x82`).
    pub parental_vengeance: bool,
    pub group_attack: bool,
    pub group_flee: bool,
}

impl Animal {
    /// The record as the loader keeps it: seconds become milliseconds.
    pub fn from_row(row: &db::generated::dbanimals::Row<'_>) -> Animal {
        let milliseconds = |seconds: i32| seconds.saturating_mul(1000);
        let animal = Animal {
            index: row.index(),
            object: row.unit_type(),
            size_minimum: row.herd_size_minimum(),
            size_maximum: row.herd_size_maximum(),
            breeds: row.breeds(),
            breed_minimum: milliseconds(row.breed_interval_seconds_minimum()),
            breed_maximum: milliseconds(row.breed_interval_seconds_maximum()),
            hunt_minimum: milliseconds(row.hunt_interval_seconds_minimum()),
            hunt_maximum: milliseconds(row.hunt_interval_seconds_maximum()),
            roam_minimum: row.roam_margin_minimum(),
            roam_maximum: row.roam_margin_maximum(),
            wander_minimum: milliseconds(row.wander_interval_seconds_minimum()),
            wander_maximum: milliseconds(row.wander_interval_seconds_maximum()),
            hunts_herds: row.hunts_herds(),
            stalk_minimum: milliseconds(row.stalk_interval_seconds_minimum()),
            stalk_maximum: milliseconds(row.stalk_interval_seconds_maximum()),
            calm_minimum: milliseconds(row.calm_after_attack_seconds_minimum()),
            calm_maximum: milliseconds(row.calm_after_attack_seconds_maximum()),
            newborn_size: row.newborn_size(),
            growth: row.growth_per_step(),
            growth_milliseconds: milliseconds(row.growth_interval_seconds()),
            join_distance: row.herd_join_distance(),
            parental_vengeance: row.parental_vengeance(),
            group_attack: row.group_attack(),
            group_flee: row.group_flee(),
        };
        assert_eq!(animal.index, row.index());
        assert_eq!(animal.object, row.unit_type());
        animal
    }

    /// Whether the record is usable by the herds: every range runs upward and fits the
    /// generator's exact span, the sizes are counts.
    fn sound(&self) -> bool {
        let range = |low: i32, high: i32| {
            0 <= low && low <= high && high <= crate::world::RANDOM_INTEGER_MAX as i32
        };
        let sound = self.index >= 0
            && range(self.size_minimum, self.size_maximum)
            && (!self.breeds || range(self.breed_minimum, self.breed_maximum))
            && range(self.hunt_minimum, self.hunt_maximum)
            && range(self.roam_minimum, self.roam_maximum)
            && range(self.wander_minimum, self.wander_maximum)
            && range(self.stalk_minimum, self.stalk_maximum)
            && range(self.calm_minimum, self.calm_maximum)
            && self.growth_milliseconds >= 0
            && (0..=crate::map::SIDE_MAX as i32).contains(&self.join_distance)
            && self.newborn_size.is_finite()
            && self.growth.is_finite();
        assert!(!sound || self.size_minimum >= 0, "sizes are counts");
        assert!(!sound || self.join_distance >= 0, "a distance");
        sound
    }
}

/// The animal records a world was given, by their order in `dbanimals`, borrowed from its
/// builder.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Animals<'a> {
    records: &'a [Animal],
}

impl Animals<'_> {
    /// The records the herds can use, in table order: those that are not sound (a range running
    /// down, a draw too wide) are left out.
    pub fn records(&self) -> impl DoubleEndedIterator<Item = &Animal> {
        assert!(self.records.len() <= ANIMALS_MAX, "a bounded table");
        self.records.iter().filter(|a| a.sound())
    }

    /// The record for object `object` (`EEAnimal::Find` 004cfad2: from the back, the first
    /// whose object matches).
    pub fn of_object(&self, object: u16) -> Option<&Animal> {
        let found = self.records().rev().find(|a| a.object == i32::from(object));
        assert!(found.is_none_or(|a| a.object >= 0), "an object id");
        found
    }

    /// The record of index `index` (`DAT_008cfa3c[index]`).
    pub(crate) fn of_index(&self, index: u16) -> Option<&Animal> {
        let found = self.records().find(|a| a.index == i32::from(index));
        assert!(found.is_none_or(|a| a.index >= 0), "an index");
        found
    }
}

/// One member of a herd: the unit and the herd state the original keeps on it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Member {
    pub id: u32,
    /// Its size factor (`+0x240`): 1 grown, less for a calf.
    pub size: f32,
    /// The game milliseconds of its next wander (`+0x310`) and next growth (`+0x314`).
    pub wander_at: u32,
    pub grow_at: u32,
    /// The mother that holds it (`+0x1e4`), [`NO_UNIT`] for none.
    pub mother: u32,
}

/// One herd (`EEHerd`, 0xfc bytes): an area of points (`EEAIArea`) and its members.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Herd {
    /// The player whose herd it is (`+0xac`) and the animal kind (`+0xbc`), its id among the
    /// world's herds (`+0xf6`, from the counter `+0xb68`).
    pub owner: u8,
    pub kind: u16,
    pub id: u16,
    /// The members (`+0x74`'s vector), in join order.
    pub members: [Member; MEMBERS_MAX],
    pub member_count: u8,
    /// The area's point set (`EEAIArea+0x04`, a sparse set; its count is `+0x1c`): sorted by x
    /// then y, without repeats.
    pub points: [(i32, i32); MEMBERS_MAX],
    pub point_count: u8,
    /// The roaming rectangle (`+0x84` to `+0x90`), `(x_min, y_min, x_max, y_max)`.
    pub roam: (i32, i32, i32, i32),
    /// The leader (`+0xb0`) and the threat or prey (`+0xb4`), by id, and the threat's tile when
    /// last seen (`+0x9c`, `+0xa0`).
    pub leader: u32,
    pub threat: u32,
    pub threat_tile: (i32, i32),
    /// The state (`+0xc4`) and the area of the land or water it stands on (`+0xf4`).
    pub mode: u8,
    pub area: u16,
    /// Breeds (`+0xf8`), and active (`+0xf9`).
    pub breeds: bool,
    pub active: bool,
    /// Members still growing (`+0xec`), the size it takes members up to (`+0xf0`), and the
    /// squared distance within which an animal joins (`+0xe8`).
    pub growing: u32,
    pub size_maximum: u32,
    pub join_squared: i32,
    /// Game milliseconds: the next birth (`+0xcc`), the next stalk check (`+0xd0`), when it is
    /// next due (`+0xd4`), and the predators' timers (`+0xdc`, `+0xe0`).
    pub birth_at: u32,
    pub stalk_at: u32,
    pub due: u32,
    pub hunt_at: u32,
    pub chase_until: u32,
}

impl Herd {
    /// No herd: what a builder fills the storage it lends with.
    pub const EMPTY: Herd = Herd {
        owner: 0,
        kind: 0,
        id: 0,
        members: [Member { id: 0, size: 0.0, wander_at: 0, grow_at: 0, mother: 0 }; MEMBERS_MAX],
        member_count: 0,
        points: [(0, 0); MEMBERS_MAX],
        point_count: 0,
        roam: (0, 0, 0, 0),
        leader: NO_UNIT,
        threat: NO_UNIT,
        threat_tile: (0, 0),
        mode: CALM,
        area: 0,
        breeds: false,
        active: true,
        growing: 0,
        size_maximum: 0,
        join_squared: 0,
        birth_at: 0,
        stalk_at: 0,
        due: 0,
        hunt_at: 0,
        chase_until: 0,
    };

    /// The members, in join order.
    pub fn members(&self) -> &[Member] {
        assert!(usize::from(self.member_count) <= MEMBERS_MAX, "a bounded herd");
        let members = &self.members[..usize::from(self.member_count)];
        assert!(members.iter().all(|m| m.id != NO_UNIT), "members are units");
        members
    }

    /// The area's points, sorted.
    pub fn points(&self) -> &[(i32, i32)] {
        assert!(usize::from(self.point_count) <= MEMBERS_MAX, "a bounded set");
        let points = &self.points[..usize::from(self.point_count)];
        assert!(points.windows(2).all(|w| w[0] < w[1]), "sorted, without repeats");
        points
    }

    /// Where `id` stands among the members (`EEHerd::ContainsUnit_004a00b0`).
    pub fn position(&self, id: u32) -> Option<usize> {
        let at = self.members().iter().position(|m| m.id == id);
        assert!(id != NO_UNIT || at.is_none(), "no unit is no member");
        at
    }

    /// Whether the rectangle is narrower than [`ROAM_SMALL`] on both axes.
    fn roam_small(&self) -> bool {
        let (x_min, y_min, x_max, y_max) = self.roam;
        let small = x_max - x_min < ROAM_SMALL && y_max - y_min < ROAM_SMALL;
        assert!(!small || x_max - x_min < ROAM_SMALL, "narrow across");
        small
    }
}

/// An animal made in play, waiting for its tick's end, where `EEPlayer::AddUnit` (005549d1, from
/// `RTSPlayer::AddPendingUnits` 0055f8bb) runs its owner's
/// unit-added hook (slot 48, 0055c315) and the hook has it join a herd: with the size factor,
/// next growth and mother a birth gave it (`FUN_0049eb14`), which the original keeps on the
/// unit and the port in the member record it will have.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Joining {
    pub id: u32,
    pub mother: u32,
    pub size: f32,
    pub grow_at: u32,
}

/// Animals waiting to join a herd at most **[port]**: a calf a herd in one tick, and as many as
/// [`HERDS_MAX`] herds have; one more stops the game.
pub const PENDING_MAX: usize = HERDS_MAX;

/// Every player's herds, each player's in its list's order (`EEPlayer+0x7e0`), in storage the
/// world's builder lends ([`World::set_animals`]); a world lent none has no herds.
#[derive(Debug)]
pub struct Herds<'a> {
    pub(crate) herds: &'a mut [Herd],
    pub(crate) count: u16,
    /// The last herd id given (`EEPWorldHelper_HerdID_Counter`, `DAT_00918e68`).
    pub(crate) last_id: u16,
    /// Animals added in play since the last tick's start, in the order they were added.
    pub(crate) pending: [Joining; PENDING_MAX],
    pub(crate) pending_count: u16,
    /// Whether a tick has started since the world was built or loaded: the game is under way
    /// (`DAT_00918e94` byte 3, which the unit-added hook asks), so animals placed now join
    /// herds. A builder's and a loader's units do not.
    pub(crate) live: bool,
}

impl Default for Herds<'_> {
    fn default() -> Self {
        let herds = Herds {
            herds: &mut [],
            count: 0,
            last_id: 0,
            pending: [Joining::default(); PENDING_MAX],
            pending_count: 0,
            live: false,
        };
        assert!(herds.herds.is_empty(), "no storage before it is lent");
        assert_eq!(herds.pending_count, 0, "nothing waits");
        herds
    }
}

impl Herds<'_> {
    /// What decides later play (`crate::world::fields`): the herds in use, the last id given,
    /// the animals waiting to join one. Whether the game is under way (`live`) is left out:
    /// every tick starts by raising it, and an animal added in a tick, by its commands too, asks
    /// only at the tick's end (`World::add_pending_units`), so a world just loaded, which has it
    /// down until then, plays as the one it was saved from.
    pub(crate) fn decides(&self) -> impl core::fmt::Debug + PartialEq + '_ {
        let Herds { herds: _, count, last_id, pending: _, pending_count, live: _ } = self;
        let (all, waiting) = (self.all(), self.pending());
        assert_eq!(all.len(), usize::from(*count), "every herd");
        assert_eq!(waiting.len(), usize::from(*pending_count), "every animal waiting");
        (all, last_id, waiting)
    }

    /// The animals waiting to join a herd, in the order they were added.
    pub fn pending(&self) -> &[Joining] {
        assert!(usize::from(self.pending_count) <= PENDING_MAX, "a bounded list");
        let pending = &self.pending[..usize::from(self.pending_count)];
        assert!(pending.iter().all(|j| j.id != NO_UNIT), "units wait");
        pending
    }

    /// The herds, every player's together, each player's in list order.
    pub fn all(&self) -> &[Herd] {
        assert!(usize::from(self.count) <= self.herds.len(), "inside the storage");
        let herds = &self.herds[..usize::from(self.count)];
        assert!(herds.iter().all(|h| h.member_count > 0 || h.point_count > 0), "no empty herd");
        herds
    }

    /// The herd storage's room: [`HERDS_MAX`] once lent, 0 before.
    pub(crate) fn room(&self) -> usize {
        let room = self.herds.len().min(HERDS_MAX);
        assert!(room <= HERDS_MAX, "a bounded table");
        assert!(usize::from(self.count) <= room, "the herds fit");
        room
    }
}

impl PartialEq for Herds<'_> {
    fn eq(&self, other: &Self) -> bool {
        let same = self.count == other.count
            && self.last_id == other.last_id
            && self.all() == other.all()
            && self.pending() == other.pending();
        assert!(!same || self.all().len() == other.all().len(), "equal counts");
        same
    }
}

/// Whether `animal` makes an animal of `class` a herd animal (the family test of
/// `IsHerdAnimal_0049e237`).
fn animal_family(class: &crate::classes::Class) -> bool {
    let animal = ANIMAL_FAMILIES.contains(&class.family);
    assert!(!animal || class.family > 0, "a family");
    animal
}

impl<'a> World<'a> {
    /// Gives the world the animal records (`dbanimals`) and the storage for its herds
    /// ([`HERDS_MAX`] of them, past which the rest goes unused): from now on, animals of the
    /// records' objects form herds. Records the herds could not use (a range running down, a
    /// draw too wide) are left out.
    pub fn set_animals(&mut self, records: &'a [Animal], storage: &'a mut [Herd]) {
        assert!(self.animals.records.is_empty(), "animals are given once, before play");
        assert_eq!(self.herds.count, 0, "before any herd");
        assert!(records.len() <= ANIMALS_MAX, "a bounded table: {} records", records.len());
        storage.fill(Herd::EMPTY);
        self.herds.herds = storage;
        self.animals = Animals { records };
        assert!(self.animals.records().all(Animal::sound), "only sound records are used");
    }

    /// The herds (`EEPlayer+0x7e0` of every player).
    pub fn herds(&self) -> &Herds<'a> {
        assert!(usize::from(self.herds.count) <= HERDS_MAX, "a bounded table");
        assert!(self.animals.records().count() <= ANIMALS_MAX, "a bounded table");
        &self.herds
    }

    /// The game clock in milliseconds (`DAT_00919774+0xd0`).
    pub(crate) fn herd_clock(&self) -> u32 {
        let now = self.now_milliseconds();
        // A first tick of under half a millisecond (a slow speed at a high rate) rounds to 0.
        let runs = self.clock.milliseconds() > 0.0;
        assert!(self.tick() == 0 || runs, "the clock runs with the ticks");
        now
    }

    /// The animal record of `unit`'s class, when it is a herd animal standing on the map
    /// (`IsHerdAnimal_0049e237`).
    pub(crate) fn herd_animal(&self, unit: &Unit) -> Option<Animal> {
        let class = &self.rules.classes[usize::from(unit.class)];
        if !animal_family(class) || unit.held {
            return None;
        }
        let animal = self.animals.of_object(unit.class).copied();
        assert!(animal.is_none_or(|a| a.object == i32::from(unit.class)), "its own record");
        assert!(animal.is_none() || !unit.held, "on the map");
        animal
    }

    /// The herd holding `id`, if any (the unit's `+0x200`).
    pub fn herd_of(&self, id: u32) -> Option<usize> {
        let found = self.herds.all().iter().position(|h| h.position(id).is_some());
        assert!(found.is_none_or(|h| h < usize::from(self.herds.count)), "a herd");
        assert!(id != NO_UNIT || found.is_none(), "no unit is in no herd");
        found
    }

    /// The tile `unit` stands on (`+0x1c`, `+0x20`).
    pub(crate) fn herd_tile(unit: &Unit) -> (i32, i32) {
        let (x, y) = unit.tile();
        let tile = (i32::try_from(x).expect("on the map"), i32::try_from(y).expect("on the map"));
        assert!(tile.0 >= 0 && tile.1 >= 0, "on the map");
        tile
    }

    /// The area of the land or water at `tile` (`FUN_00412f4c`), 0 off the map.
    pub(crate) fn herd_area(&self, tile: (i32, i32)) -> u16 {
        let side = self.map().side();
        let (Ok(x), Ok(y)) = (u32::try_from(tile.0), u32::try_from(tile.1)) else { return 0 };
        let area = if x < side && y < side { self.area_at((x, y)) } else { 0 };
        assert!(area == 0 || (x < side && y < side), "on the map");
        area
    }

    /// `EEPlayer::AssignHerds` (005560c3) for `player`, as the scenario editor's way into play
    /// runs it for the world's own animals (`RestartLoadedGame_0065f4c6`, before the towns;
    /// `World::start_loaded_game` of a test play), and no other start of a game does: the player's herd
    /// animals in no herd yet, gathered in its unit list's order, each from the last joins or
    /// founds a herd ([`World::join_herd`]).
    pub fn assign_herds(&mut self, player: u8) {
        assert!(usize::from(player) < crate::world::PLAYER_COUNT_MAX, "a player slot");
        let mut candidates = [(0u32, 0u32); CANDIDATES_MAX];
        let mut before = u32::MAX;
        for _ in 0..=self.units().len() / CANDIDATES_MAX {
            let count = self.herd_candidates((player, before), &mut candidates);
            let Some(&(first, _)) = candidates[..count].first() else { break };
            for &(_, index) in candidates[..count].iter().rev() {
                let id = self.units()[crate::map::index(index)].id;
                let joining = Joining { id, mother: NO_UNIT, size: GROWN, grow_at: 0 };
                let _ = self.join_herd(index, joining);
            }
            assert!(first < before, "nearer the list's front");
            before = first;
        }
        assert!(usize::from(self.herds.count) <= HERDS_MAX, "a bounded table");
    }

    /// `player`'s herd animals in no herd, the last [`CANDIDATES_MAX`] of those at places of its
    /// unit list (`player+0x450`, `crate::owner_lists`) under `before`, into `out` as `(list
    /// place, slot)` in the list's order. Returns how many: none once every one was taken.
    fn herd_candidates(
        &self,
        (player, before): (u8, u32),
        out: &mut [(u32, u32); CANDIDATES_MAX],
    ) -> usize {
        let mut count = 0usize;
        // A full `out` goes round: the first of the last ones is then where the next would go.
        for (place, slot) in (0..before).zip(self.owner_list(player)) {
            let unit = &self.units()[crate::map::index(slot)];
            if !unit.alive || self.herd_animal(unit).is_none() || self.herd_of(unit.id).is_some() {
                continue;
            }
            out[count % CANDIDATES_MAX] = (place, slot);
            count += 1;
        }
        if count > CANDIDATES_MAX {
            out.rotate_left(count % CANDIDATES_MAX);
            count = CANDIDATES_MAX;
        }
        assert!(out[..count].windows(2).all(|w| w[0].0 < w[1].0), "distinct list places");
        assert!(count <= CANDIDATES_MAX, "a bounded list");
        assert!(out[..count].iter().all(|c| self.units()[crate::map::index(c.1)].owner == player));
        count
    }

    /// `JoinOrCreateHerd_00554bfd`: the herd animal at slot `index`, with the size, next growth
    /// and mother ([`NO_UNIT`] for none) of `joining`, joins a herd of its owner's.
    /// The herds are walked from the list's back: each that would take it
    /// ([`World::herd_accepts`]) is a candidate, and one that already holds it ends the walk.
    /// One candidate takes it; of several, the one holding its mother, the last such from the
    /// back, else one drawn (`FUN_005531c2(0, n − 1)`); with none, a new herd is made and takes
    /// it, and is kept if it did. Returns whether the animal is in a herd.
    pub(crate) fn join_herd(&mut self, index: u32, joining: Joining) -> bool {
        let unit = self.units()[crate::map::index(index)];
        assert_eq!(unit.id, joining.id, "the unit joining");
        let mother = joining.mother;
        let Some(animal) = self.herd_animal(&unit) else { return false };
        let mut candidates = [0u16; HERDS_MAX];
        let mut count = 0usize;
        let herds = usize::from(self.herds.count);
        for at in (0..herds).rev().filter(|&h| self.herds.herds[h].owner == unit.owner) {
            if self.herd_accepts(at, &unit) {
                candidates[count] = u16::try_from(at).expect("a bounded table");
                count += 1;
            }
            if self.herds.herds[at].position(unit.id).is_some() {
                return true;
            }
        }
        let chosen = match count {
            0 => None,
            1 => Some(candidates[0]),
            _ => {
                let holding = (mother != NO_UNIT)
                    .then(|| {
                        candidates[..count]
                            .iter()
                            .rev()
                            .find(|&&h| self.herds.herds[usize::from(h)].position(mother).is_some())
                    })
                    .flatten()
                    .copied();
                let drawn = |world: &mut Self| {
                    let last = u32::try_from(count - 1).expect("a bounded table");
                    candidates[crate::map::index(world.random_integer(0, last))]
                };
                Some(holding.unwrap_or_else(|| drawn(self)))
            }
        };
        assert!(count <= HERDS_MAX, "a bounded list");
        match chosen {
            Some(herd) => self.add_to_herd(usize::from(herd), index, (animal, joining)),
            None => self.found_herd(index, (animal, joining)),
        }
    }

    /// A new herd (`EEHerd::EEHerd_0049c73c`) of `unit`'s owner and kind, which takes it: the
    /// next herd id; with breeding, the first birth's time drawn from the record's range (not
    /// added to the clock); then the herd's size drawn. The herd is kept at the back of the
    /// list when the animal joins it. Returns whether it did. With no room for it the game stops.
    fn found_herd(&mut self, index: u32, (animal, joining): (Animal, Joining)) -> bool {
        let unit = self.units()[crate::map::index(index)];
        self.herds.last_id = self.herds.last_id.wrapping_add(1);
        let mut herd = Herd::EMPTY;
        herd.owner = unit.owner;
        herd.kind = u16::try_from(animal.index).expect("a sound record");
        herd.id = self.herds.last_id;
        self.serial_given(crate::record_serials::Named::Herd(herd.id));
        herd.join_squared = animal.join_distance * animal.join_distance;
        herd.breeds = animal.breeds;
        let draw = |world: &mut Self, low: i32, high: i32| {
            let (low, high) = (low.unsigned_abs(), high.unsigned_abs());
            world.random_integer(low, high)
        };
        if herd.breeds {
            herd.birth_at = draw(self, animal.breed_minimum, animal.breed_maximum);
        }
        herd.size_maximum = draw(self, animal.size_minimum, animal.size_maximum);
        let count = usize::from(self.herds.count);
        let at = crate::room::place("herds", count, self.herds.room());
        self.herds.herds[at] = herd;
        self.herds.count += 1;
        let joined = self.add_to_herd(at, index, (animal, joining));
        if !joined {
            self.herds.count -= 1;
            self.herds.herds[at] = Herd::EMPTY;
        }
        assert!(usize::from(self.herds.count) <= HERDS_MAX, "a bounded table");
        assert_eq!(joined, self.herd_of(unit.id) == Some(at), "kept with its member");
        joined
    }

    /// Whether herd `at` takes `unit` (`FUN_0049efdb`): the herd's owner and kind, room below
    /// its size; then an empty point set takes it, and otherwise it must stand in the same
    /// area (or the herd have none), inside the hull of the points or within the join
    /// distance of the hull's nearest point.
    pub(crate) fn herd_accepts(&self, at: usize, unit: &Unit) -> bool {
        let herd = &self.herds.herds[at];
        if unit.owner != herd.owner || self.herd_animal(unit).is_none() {
            return false;
        }
        let kind = self.animals.of_object(unit.class).map(|a| a.index);
        let members = u32::from(herd.member_count);
        if kind != Some(i32::from(herd.kind)) || members >= herd.size_maximum {
            return false;
        }
        if herd.point_count == 0 {
            return true;
        }
        let tile = Self::herd_tile(unit);
        if herd.area != 0 && self.herd_area(tile) != herd.area {
            return false;
        }
        let set = rts_engine::points::Sorted::new(herd.points());
        let mut vertices = [(0i32, 0i32); MEMBERS_MAX + 1];
        let hull = rts_engine::points::Hull::of(&set, &mut vertices);
        let accepts = hull.contains(tile)
            || rts_engine::points::squared(closest_on_hull(hull.vertices(), tile), tile)
                <= i64::from(herd.join_squared);
        assert!(herd.point_count > 0, "a hull to measure");
        accepts
    }
}

/// The hull's point nearest `point` (`EEAIArea::GetClosestHullPoint` 004113e2 asking the hull,
/// `U2DPolygon<>::virtual_5` 0041553f) for a point outside it. The nearest vertex `v` comes
/// first (`U2DPolygon::GetNearestVertexIndex` 00415e90: from the last vertex down, strictly
/// nearer); the point itself when it is that vertex or the hull is empty, the first vertex for a
/// hull of one. Then the unit vector `u` from `v` toward the point is held against each edge at
/// `v` as a unit vector `e` (`GEVector::Normalize`), the cosine `(e.z·u.z + e.y·u.y) + u.x·e.x`
/// on the stack: the edge to the vertex before `v`, then (with three or more vertices) to the
/// one after. An edge whose cosine is not below 0 gives the point's foot on its line
/// ([`project_on_edge`], with no test of the edge's end); the second foot replaces the first
/// when the first's squared distance (`IntPointSquaredDistanceFloat_0041210d`, stored) is 0 or
/// the second's is below it. With no foot, `v`.
pub(crate) fn closest_on_hull(vertices: &[(i32, i32)], point: (i32, i32)) -> (i32, i32) {
    use rts_engine::points::squared;
    let count = vertices.len();
    if count == 0 {
        return point;
    }
    let mut nearest = count - 1;
    for at in (0..count - 1).rev() {
        if squared(vertices[at], point) < squared(vertices[nearest], point) {
            nearest = at;
        }
    }
    let vertex = vertices[nearest];
    if vertex == point {
        return point;
    }
    if count < 2 {
        return vertices[0];
    }
    let before = if nearest < 1 { count } else { nearest } - 1;
    let after = if nearest < count - 1 { nearest + 1 } else { 0 };
    let toward = unit_between(vertex, point);
    let cosine = |other: (i32, i32)| {
        let edge = unit_between(vertex, other);
        X87::load(edge[2]) * toward[2]
            + X87::load(edge[1]) * toward[1]
            + X87::load(toward[0]) * edge[0]
    };
    let first = cosine(vertices[before]);
    let mut found = None;
    let mut least = 0.0f32;
    if first >= 0.0 {
        let foot = project_on_edge(point, first.store(), vertex, vertices[before]);
        least = tile_distance_squared(foot, point).store();
        found = Some(foot);
    }
    if count > 2 && after != before {
        let second = cosine(vertices[after]);
        if second >= 0.0 {
            let foot = project_on_edge(point, second.store(), vertex, vertices[after]);
            if least == 0.0 || tile_distance_squared(foot, point) < least {
                found = Some(foot);
            }
        }
    }
    assert!(before < count && after < count, "vertices of the hull");
    assert!(vertices.contains(&vertex), "a hull's vertex");
    found.unwrap_or(vertex)
}

/// `(other − from)` as a unit vector on the ground (`fild`, `fisub`, `fstp dword`, then
/// `GEVector::Normalize`).
fn unit_between(from: (i32, i32), other: (i32, i32)) -> [f32; 3] {
    #[allow(clippy::cast_precision_loss, reason = "a difference of tiles, exact")]
    let difference = [(other.0 - from.0) as f32, (other.1 - from.1) as f32, 0.0];
    let unit = rts_engine::transformation::normalize_vector(difference);
    assert!(unit[2] == 0.0, "on the ground");
    assert!(unit[0].abs() <= 1.0 && unit[1].abs() <= 1.0, "a unit vector");
    unit
}

/// `IntPointSquaredDistanceFloat_0041210d`: `dx²` loaded, `dy²` added, on the stack.
fn tile_distance_squared(a: (i32, i32), b: (i32, i32)) -> X87 {
    let (dx, dy) = (i64::from(a.0 - b.0), i64::from(a.1 - b.1));
    #[allow(clippy::cast_precision_loss, reason = "squares of map distances, exact")]
    let squared = X87::load_double((dx * dx) as f64) + X87::load_double((dy * dy) as f64);
    assert!(squared.double() >= 0.0, "a square");
    assert!(dx * dx <= i64::from(i32::MAX), "the original's 32-bit square");
    squared
}

/// `U2DPolygon<>::virtual_4` (00415461): the foot of `point` on the line from `vertex` toward
/// `other`, given the cosine of the angle at `vertex`: the distance from `vertex` to the point
/// (`IntPointDistance_004120d7`, the double root of `dx² + dy²`) times the cosine, kept on the
/// stack, then each coordinate `e·t + vertex` (`fmul`, `fiadd`) truncated by `_ftol`, `e` the
/// unit vector along the edge. The point itself when it is either end or the edge has none.
pub(crate) fn project_on_edge(
    point: (i32, i32),
    cosine: f32,
    vertex: (i32, i32),
    other: (i32, i32),
) -> (i32, i32) {
    if vertex == other || point == vertex || point == other {
        return point;
    }
    let edge = unit_between(vertex, other);
    let (dx, dy) = (i64::from(vertex.0 - point.0), i64::from(vertex.1 - point.1));
    #[allow(clippy::cast_precision_loss, reason = "squares of map distances, exact")]
    let squared = (dx * dx + dy * dy) as f64;
    let along = X87::load_double(rts_engine::scalar::sqrt_double(squared)) * cosine;
    let x = (X87::load(edge[0]) * along + f64_of(vertex.0)).truncate();
    let y = (X87::load(edge[1]) * along + f64_of(vertex.1)).truncate();
    assert!(squared > 0.0, "the point is not the vertex");
    assert!(cosine.is_finite(), "a cosine");
    (x, y)
}

/// An integer as `fiadd` adds it.
fn f64_of(value: i32) -> X87 {
    X87::load_double(f64::from(value))
}

impl World<'_> {
    /// `FUN_0049c882`: herd `at` takes the animal at slot `index` as `joining` (its size factor,
    /// next growth and mother). A herd with points takes it without asking; an empty one asks
    /// ([`World::herd_accepts`]). A young member counts as growing; the herd takes the area the
    /// animal stands in; the member's next wander is drawn from now (`FUN_005531c2`); and when it
    /// is grown or the roaming rectangle is still small, the point set is rebuilt from the
    /// members' tiles ([`World::rebuild_herd_points`]). Returns whether it joined.
    fn add_to_herd(&mut self, at: usize, index: u32, (animal, joining): (Animal, Joining)) -> bool {
        let unit = self.units()[crate::map::index(index)];
        let herd = &self.herds.herds[at];
        if herd.point_count == 0 && !self.herd_accepts(at, &unit) {
            return false;
        }
        crate::room::place("herd's members", usize::from(herd.member_count), MEMBERS_MAX);
        let Joining { size, mother, grow_at, .. } = joining;
        let area = self.herd_area(Self::herd_tile(&unit));
        let now = self.herd_clock();
        let wander = self.random_integer(
            animal.wander_minimum.unsigned_abs(),
            animal.wander_maximum.unsigned_abs(),
        );
        let roams = !self.kind(unit.owner, unit.class).herds_still;
        let herd = &mut self.herds.herds[at];
        if size != GROWN {
            herd.growing += 1;
        }
        herd.area = area;
        let member = Member { id: unit.id, size, wander_at: now + wander, grow_at, mother };
        herd.members[usize::from(herd.member_count)] = member;
        herd.member_count += 1;
        // The herd is as active as its newest member's stats let it roam (`+0xf9` from the
        // stats' `+0x160`, `FUN_0049c882`; trigger class attribute 40).
        herd.active = roams;
        if size == GROWN || herd.roam_small() {
            self.rebuild_herd_points(at, animal, true);
        }
        // A startled animal (`+0x344`, an eagle from a forest) sets the herd leaving the map.
        if unit.startled {
            self.herds.herds[at].mode = crate::herd_leaving::LEAVING;
        }
        assert!(self.herds.herds[at].position(unit.id).is_some(), "a member now");
        assert!(usize::from(self.herds.herds[at].member_count) <= MEMBERS_MAX);
        true
    }

    /// `EEHerd::AddPoint` (0049d502, the area's slot 2) with the members' tiles, or with none
    /// when `members` is false: the point set is made afresh from them
    /// (`U2DSparseArrayPointContainer::Create`) and the hull with it; then, the game not
    /// loading, the roaming rectangle is the points' box widened on every side by a margin
    /// drawn from `FUN_005531c2((max − min) / 2, max)`, held at 0 below and not at the map's
    /// edge; while a file loads (`DAT_00918e98`) only a rectangle under 5 tiles both ways is
    /// remade, with its draw (`crate::herd_load`); last the leader is chosen again
    /// ([`World::choose_herd_leader`]).
    pub(crate) fn rebuild_herd_points(&mut self, at: usize, animal: Animal, members: bool) {
        let mut points = [(0i32, 0i32); MEMBERS_MAX];
        let mut count = 0usize;
        if members {
            for member in self.herds.herds[at].members() {
                let unit = self.unit(member.id);
                if let Some(unit) = unit.filter(|u| !u.held) {
                    points[count] = Self::herd_tile(unit);
                    count += 1;
                }
            }
        }
        points[..count].sort_unstable();
        let mut distinct = 0usize;
        for i in 0..count {
            if distinct == 0 || points[distinct - 1] != points[i] {
                points[distinct] = points[i];
                distinct += 1;
            }
        }
        let bounds = points[..distinct].iter().fold(None, |b: Option<(i32, i32, i32, i32)>, p| {
            Some(b.map_or((p.0, p.1, p.0, p.1), |b| {
                (b.0.min(p.0), b.1.min(p.1), b.2.max(p.0), b.3.max(p.1))
            }))
        });
        // An empty hull's box is cleared (`U2DConvexHull::Clear_00416a40`).
        let (x_min, y_min, x_max, y_max) = bounds.unwrap_or((0, 0, 0, 0));
        let remade = !self.recording.loading || self.herds.herds[at].roam_small();
        let (low, high) = (animal.roam_minimum.unsigned_abs(), animal.roam_maximum.unsigned_abs());
        let margin = if remade {
            i32::try_from(self.random_integer((high - low) / 2, high)).expect("small")
        } else {
            0
        };
        let herd = &mut self.herds.herds[at];
        herd.points = points;
        herd.point_count = u8::try_from(distinct).expect("a bounded set");
        // What dedup left past the set is nothing: a loaded herd has none of it.
        herd.points[distinct..].fill((0, 0));
        if remade {
            herd.roam =
                ((x_min - margin).max(0), (y_min - margin).max(0), x_max + margin, y_max + margin);
        }
        self.choose_herd_leader(at);
        assert!(self.herds.herds[at].roam.0 <= self.herds.herds[at].roam.2, "a rectangle");
        assert!(distinct <= count, "repeats dropped");
    }

    /// `EEHerd::UpdateLeader_0049d43e`: the member with the most hit points (`+0x3c`), the
    /// first in join order on a tie, leads when it is another than the leader; with no members
    /// the leader stays.
    fn choose_herd_leader(&mut self, at: usize) {
        let mut best: Option<(u32, u32)> = None;
        for member in self.herds.herds[at].members() {
            let hit_points = self.unit(member.id).map_or(0, |u| u.hit_points);
            if best.is_none_or(|(_, most)| most < hit_points) {
                best = Some((member.id, hit_points));
            }
        }
        if let Some((id, _)) = best {
            self.herds.herds[at].leader = id;
        }
        assert!(best.is_none() || self.herds.herds[at].leader != NO_UNIT, "a leader");
        assert!(best.is_some() || self.herds.herds[at].member_count == 0, "no member, no pick");
    }

    /// `EEPlayer::RemoveUnitFromHerd` (00559cfa), as a herd animal at slot `index` dies
    /// (`EEPlayer::OnUnitKilled` 0055c397): every herd of its owner's that holds it, from the
    /// list's back, lets it go ([`World::remove_from_herd`]) and is deleted once its point set is
    /// empty. Its calves are let go too, as the mother's body releases what it holds
    /// (`ReleaseHeldUnits` 005e9412).
    #[inline(never)]
    pub(crate) fn leave_herd(&mut self, index: u32) {
        let unit = self.units()[crate::map::index(index)];
        if self.herd_animal(&unit).is_none() {
            return;
        }
        for herd in self.herds.herds[..usize::from(self.herds.count)].iter_mut() {
            for member in herd.members[..usize::from(herd.member_count)].iter_mut() {
                if member.mother == unit.id {
                    member.mother = NO_UNIT;
                }
            }
        }
        for waiting in self.herds.pending[..usize::from(self.herds.pending_count)].iter_mut() {
            if waiting.mother == unit.id {
                waiting.mother = NO_UNIT;
            }
        }
        for at in (0..usize::from(self.herds.count)).rev() {
            let herd = &self.herds.herds[at];
            if herd.owner != unit.owner || herd.position(unit.id).is_none() {
                continue;
            }
            self.remove_from_herd(at, unit.id);
            if self.herds.herds[at].point_count == 0 {
                let count = usize::from(self.herds.count);
                self.herds.herds.copy_within(at + 1..count, at);
                self.herds.herds[count - 1] = Herd::EMPTY;
                self.herds.count -= 1;
            }
        }
        assert!(self.herd_of(unit.id).is_none(), "in no herd any more");
        assert!(usize::from(self.herds.count) <= HERDS_MAX);
    }

    /// `EEHerd::RemoveUnit_0049e57f`: the member leaves; a leader that leaves is no longer one;
    /// and when no member is left, the point set is made empty through `EEHerd::AddPoint`,
    /// with its margin's draw.
    fn remove_from_herd(&mut self, at: usize, id: u32) {
        let herd = &mut self.herds.herds[at];
        let position = herd.position(id).expect("the caller found it");
        let count = usize::from(herd.member_count);
        herd.members.copy_within(position + 1..count, position);
        herd.members[count - 1] = Member::default();
        herd.member_count -= 1;
        if herd.leader == id {
            herd.leader = NO_UNIT;
        }
        let kind = herd.kind;
        if herd.member_count == 0 {
            let animal = *self.animals.of_index(kind).expect("a herd's kind is a record");
            self.rebuild_herd_points(at, animal, false);
        }
        assert!(self.herds.herds[at].position(id).is_none(), "gone");
        assert_eq!(usize::from(self.herds.herds[at].member_count), count - 1);
    }
}

impl World<'_> {
    #[cfg(test)]
    /// Every player's herds, from player 0 up, each player's from its list's back, as its
    /// upkeep walks them (`EEPlayer::UpdateUpkeep` 0055c802): a herd due (`+0xd4` not past the
    /// clock) and active updates ([`World::update_herd`]). The tick runs each player's herds
    /// inside that player's upkeep ([`World::update_herds_of`], `crate::tick`), after its groups
    /// and before its air traffic.
    #[inline(never)]
    pub(crate) fn update_herds(&mut self) {
        let players = u8::try_from(crate::world::PLAYER_COUNT_MAX).expect("small");
        for player in 0..players {
            self.update_herds_of(player);
        }
        assert!(usize::from(self.herds.count) <= HERDS_MAX, "a bounded table");
    }

    /// Player `player`'s herds, from its list's back, in its upkeep (0055c802).
    pub(crate) fn update_herds_of(&mut self, player: u8) {
        if self.herds.count == 0 {
            return;
        }
        let now = self.herd_clock();
        let mut at = usize::from(self.herds.count);
        for _ in 0..HERDS_MAX {
            if at == 0 {
                break;
            }
            at -= 1;
            let herd = &self.herds.herds[at];
            if herd.owner == player && herd.due <= now && herd.active {
                self.update_herd(at, now);
            }
            // Then a herd gone off the map has its units killed (`KillHerdUnits` 00557535),
            // due or not.
            let herd = &self.herds.herds[at];
            if herd.owner == player && herd.mode == KILLED {
                self.kill_herd_units(at);
            }
            at = at.min(usize::from(self.herds.count));
        }
        assert!(usize::from(self.herds.count) <= HERDS_MAX, "a bounded table");
        assert_eq!(now, self.herd_clock(), "the clock stands still");
    }

    /// `EEPlayer::UpdateTimedEvents_0049e158` on herd `at`: with members growing, they are
    /// counted again and each young one whose time has come grows ([`World::grow_herd_member`]);
    /// then the herd's state runs, and the herd is next due when it says.
    fn update_herd(&mut self, at: usize, now: u32) {
        let kind = self.herds.herds[at].kind;
        let Some(animal) = self.animals.of_index(kind).copied() else { return };
        if self.herds.herds[at].growing != 0 {
            self.herds.herds[at].growing = 0;
            for m in (0..usize::from(self.herds.herds[at].member_count)).rev() {
                let member = self.herds.herds[at].members[m];
                if member.size < GROWN {
                    self.herds.herds[at].growing += 1;
                    if member.grow_at <= now {
                        self.grow_herd_member(at, m, (animal, now));
                    }
                }
            }
        }
        let after = match self.herds.herds[at].mode {
            CALM => self.calm_herd(at, (animal, now)),
            crate::stalking::STALKING => self.stalk_with_herd(at, now),
            crate::stalking::ATTACKING => self.attack_with_herd(at),
            crate::herd_leaving::LEAVING => self.herd_leaves_map(at),
            crate::sea_hunts::FOLLOWING => self.dolphins_follow(at, now),
            crate::sea_hunts::CIRCLING => self.sharks_circle(at, now),
            // State 4 does nothing.
            _ => DUE_AFTER,
        };
        self.herds.herds[at].due = now + after;
        assert!(self.herds.herds[at].due > now, "due again later");
        assert!(after >= DUE_AFTER, "a second at least");
    }

    /// `GrowHerdAnimal_0049df8a`: the member's size factor grows by its kind's step, to 1 at
    /// most (`EEComplexUnit::SetSizeFactor` 005f0133, [`World::set_size_factor`]), and its next
    /// growth is set; grown, it leaves its mother.
    fn grow_herd_member(&mut self, at: usize, m: usize, (animal, now): (Animal, u32)) {
        let before = self.herds.herds[at].members[m];
        let size = (before.size + animal.growth).min(GROWN);
        if let Some(index) = self.index_of(before.id) {
            self.set_size_factor(index, before.size, size);
        }
        let herd = &mut self.herds.herds[at];
        let member = &mut herd.members[m];
        member.size = size;
        member.grow_at = now.wrapping_add(animal.growth_milliseconds.unsigned_abs());
        if member.size >= GROWN && member.mother != NO_UNIT {
            herd.growing = herd.growing.saturating_sub(1);
            member.mother = NO_UNIT;
        }
        assert!(self.herds.herds[at].members[m].size <= GROWN, "grown at most");
        assert!(m < usize::from(self.herds.herds[at].member_count), "a member");
    }

    /// `EEComplexUnit::SetSizeFactor` (005f0133) on unit `index`, whose factor (`+0x240`, kept
    /// in its herd's member record) goes from `before` to `size`: nothing when both are 1;
    /// below 1 the body's scale (`+0x174`) becomes the stats' scale (`stats+0x98`) times the
    /// factor, stored; at 1 it is the stats' scale again. Below 1 the collision radius
    /// (`+0x244`) becomes the class's inner sphere (`class+0x474`) times the factor, stored, at
    /// least 0.05 (`DAT_00825508`), when that sphere is above 0 (else it keeps its radius); at 1
    /// it is the class's again. The unit's hot record takes the new radius.
    pub(crate) fn set_size_factor(&mut self, index: u32, before: f32, size: f32) {
        /// The least collision radius a factor leaves (`DAT_00825508`).
        const RADIUS_MIN: f32 = f32::from_bits(0x3d4c_cccd);
        if size == GROWN && before == GROWN {
            return;
        }
        let unit = self.units()[crate::map::index(index)];
        let stats = self.class_of(&unit).model_scale;
        let sphere = self.rules.classes[usize::from(unit.class)].inner_collision_sphere;
        assert!(sphere.is_finite() && stats.is_finite(), "a class's sphere and scale");
        let (scale, radius) = if size < GROWN {
            let radius =
                if 0.0 < sphere { (sphere * size).max(RADIUS_MIN) } else { unit.collision_radius };
            (stats * size, radius)
        } else {
            (stats, sphere)
        };
        let sized = self.unit_mut(index);
        (sized.scale, sized.collision_radius) = (scale, radius);
        self.refresh_hot(index);
        assert!(size > GROWN || scale.to_bits() == (stats * size).to_bits(), "scaled");
        assert!(!size.is_nan() && radius.is_finite(), "a factor and a radius");
        assert!(size >= GROWN || sphere <= 0.0 || radius >= RADIUS_MIN, "at least the least");
    }

    /// The calm state (`FUN_0049f5ef`) of an active herd: each member from the back that is
    /// idle (Idle, or Circle for a bird), not frozen, on the map, past its next wander and with
    /// no mother wanders ([`World::wander`]). Then the predators' timers: a dolphins' herd
    /// (kind 11) whose `+0xdc` has come draws a chance to stalk (`URandom::Generate`) and its
    /// next time; a sharks' herd (kind 10) does the same with `+0xe0`; and a kind that stalks
    /// other herds (`+0x86`, the wolf) looks for prey when `+0xd0` has come
    /// ([`World::find_herd_prey`]), stalking it (state 2) when found, and draws its next time.
    /// A chance won looks for prey (`FUN_0049cc37`, `TargetFirstPreyInArea_0049d216`,
    /// `crate::sea_hunts`), and the herd hunts (state 7 or 9) when it holds one.
    fn calm_herd(&mut self, at: usize, (animal, now): (Animal, u32)) -> u32 {
        if !self.herds.herds[at].active {
            return DUE_AFTER;
        }
        for m in (0..usize::from(self.herds.herds[at].member_count)).rev() {
            let member = self.herds.herds[at].members[m];
            let Some(index) = self.index_of(member.id) else { continue };
            let unit = self.units()[crate::map::index(index)];
            let idle = WANDERS_FROM.contains(&unit.action);
            // The member's own stats must let it roam (`+0x34`'s `+0x160`).
            let roams = !self.kind(unit.owner, unit.class).herds_still;
            if unit.alive
                && roams
                && !unit.frozen
                && !unit.held
                && idle
                && self.herds.herds[at].mode == CALM
                && member.wander_at < now
                && member.mother == NO_UNIT
            {
                self.wander(at, index, (animal, now));
            }
        }
        // A breeding herd under its size gives birth once its time is past (`FUN_0049eb14`).
        let herd = self.herds.herds[at];
        if herd.breeds && u32::from(herd.member_count) < herd.size_maximum && herd.birth_at < now {
            let _ = self.give_birth(at, now);
        }
        let draw = |world: &mut Self, low: i32, high: i32| {
            now + world.random_integer(low.unsigned_abs(), high.unsigned_abs())
        };
        let herd = self.herds.herds[at];
        if herd.mode == CALM {
            if animal.index == STALKS_IN_STATE_7 && herd.hunt_at <= now {
                if self.random_quotient() <= HUNT_CHANCE && self.follow_ship(at) {
                    self.hunt_begun(at, crate::sea_hunts::FOLLOWING);
                }
                self.herds.herds[at].hunt_at = draw(self, animal.hunt_minimum, animal.hunt_maximum);
            }
            let calm = self.herds.herds[at].mode == CALM;
            if calm && animal.index == HUNTS_IN_STATE_9 && herd.chase_until <= now {
                if self.random_quotient() <= HUNT_CHANCE && self.hunt_with_sharks(at) {
                    self.hunt_begun(at, crate::sea_hunts::CIRCLING);
                }
                let until = draw(self, animal.hunt_minimum, animal.hunt_maximum);
                self.herds.herds[at].chase_until = until;
            }
        }
        if animal.hunts_herds && herd.stalk_at <= now {
            if self.find_herd_prey(at) {
                self.herds.herds[at].mode = crate::stalking::STALKING;
            }
            let stalk = draw(self, animal.stalk_minimum, animal.stalk_maximum);
            self.herds.herds[at].stalk_at = stalk;
        }
        let mode = self.herds.herds[at].mode;
        assert!(
            mode <= crate::stalking::STALKING
                || mode == crate::sea_hunts::FOLLOWING
                || mode == crate::sea_hunts::CIRCLING
        );
        assert!(at < usize::from(self.herds.count), "the herd stays");
        DUE_AFTER
    }

    /// A sea hunt begun from the calm state (`FUN_0049f5ef`): with a prey still held, its tile
    /// is kept (`+0x9c`) and the herd enters `mode` (7 the dolphins, 9 the sharks).
    fn hunt_begun(&mut self, at: usize, mode: u8) {
        let threat = self.herds.herds[at].threat;
        let Some(index) = self.index_of(threat).filter(|_| threat != NO_UNIT) else { return };
        let tile = self.sea_anchor(index);
        let herd = &mut self.herds.herds[at];
        herd.threat_tile = tile;
        herd.mode = mode;
        assert!(mode == crate::sea_hunts::FOLLOWING || mode == crate::sea_hunts::CIRCLING);
        assert_eq!(self.herds.herds[at].mode, mode, "hunting");
    }

    /// `FUN_0049d5f7`: a member with no mother wanders. Up to fifteen tiles are drawn in the
    /// roaming rectangle (`EEHerd::GetRandomTile`: x then y, `FUN_005531c2`) until one the
    /// member may stand on ([`World::herd_may_stand`]); the last drawn is kept either way. When
    /// it is on the map and in the member's area, a point inside it is drawn (two
    /// `FUN_005531a8(0.01, 0.99)`), the member is sent there (a location goal and
    /// PrepareToMove, [`World::send_herd_member`]), and its next wander is drawn from now.
    /// Sent, its calves follow, the largest first: one past 0.79 of its size tries five tiles
    /// round the mother's, each not taken by a calf before it, and takes the first the **mother**
    /// may stand on; every calf draws its point and is sent, and redraws its mother's next wander.
    /// The goal holds the drawn point, which the path's last leg aims at once it reaches the
    /// tile (`SnapLastWaypoint`, `crate::paths`).
    ///
    /// The original takes an area kept at the herd's `+0xc0` before the member's own; nothing
    /// sets it but its reset to none (0049d3c9) and a file that holds one.
    fn wander(&mut self, at: usize, index: u32, (animal, now): (Animal, u32)) {
        let unit = self.units()[crate::map::index(index)];
        let home = self.herd_area(Self::herd_tile(&unit));
        let mut tile = Self::herd_tile(&unit);
        let mut found = false;
        for _ in 0..WANDER_TRIES {
            if found {
                break;
            }
            let (x_min, y_min, x_max, y_max) = self.herds.herds[at].roam;
            let x = x_min + self.span_draw(x_max - x_min);
            let y = y_min + self.span_draw(y_max - y_min);
            tile = (x, y);
            found = self.herd_may_stand(at, &unit, tile);
        }
        let side = i32::try_from(self.map().side()).expect("a small map");
        if !(tile.0 < side && tile.1 < side) || self.herd_area(tile) != home {
            return;
        }
        let point = self.wander_point(tile);
        let sent = self.send_herd_member(index, tile, (point, animal.hunts_herds));
        let draw = |world: &mut Self| {
            now + world.random_integer(
                animal.wander_minimum.unsigned_abs(),
                animal.wander_maximum.unsigned_abs(),
            )
        };
        let position = self.herds.herds[at].position(unit.id).expect("a member wanders");
        self.herds.herds[at].members[position].wander_at = draw(self);
        if sent {
            self.calves_follow(at, (unit.id, tile), animal.hunts_herds, draw);
        }
        assert!(tile.0 >= 0 && tile.1 >= 0, "the rectangle starts on the map");
        assert!(self.herds.herds[at].position(unit.id).is_some(), "still a member");
    }

    /// The calves of `mother` follow it to `tile` (the end of [`World::wander`]). The original
    /// walks her own vector (`+0xb8`) from its last, and `FUN_005e85f1` sorts that by rising size
    /// (`+0x240`) as each calf is born, so the largest, the first born, goes first: the order
    /// they were born in, which is their ids' order. The vector is hers whatever herd a calf is
    /// in: one born where her herd takes no one (its area is not hers any more, 0049efdb) joins
    /// another herd and still follows her. The tile test is asked of the mother (0049d96a), so a
    /// tile another of her calves stands on is free, and hers is not.
    fn calves_follow(
        &mut self,
        at: usize,
        (mother, tile): (u32, (i32, i32)),
        engage: bool,
        draw: impl Fn(&mut Self) -> u32,
    ) {
        let side = i32::try_from(self.map().side()).expect("a small map");
        let (x_low, y_low) = ((tile.0 - 1).max(0), (tile.1 - 1).max(0));
        let (x_high, y_high) = ((tile.0 + 1).min(side - 1), (tile.1 + 1).min(side - 1));
        let mut taken = [(0i32, 0i32); MEMBERS_MAX];
        let mut taken_count = 0usize;
        let Some(parent) = self.index_of(mother) else { return };
        let mut after = None;
        for _ in 0..MEMBERS_MAX {
            let Some(calf) = self.next_calf(mother, after) else { break };
            after = Some(calf.id);
            let Some(index) = self.index_of(calf.id) else { continue };
            let parent = self.units()[crate::map::index(parent)];
            let mut spot = tile;
            if calf.size > CALF_ROAMS {
                for _ in 0..CALF_TRIES {
                    let x = x_low + self.span_draw(x_high - x_low);
                    let y = y_low + self.span_draw(y_high - y_low);
                    let free = !taken[..taken_count].contains(&(x, y));
                    if free && self.herd_may_stand(at, &parent, (x, y)) {
                        taken[taken_count] = (x, y);
                        taken_count += 1;
                        spot = (x, y);
                        break;
                    }
                }
            }
            let point = self.wander_point(spot);
            let _ = self.send_herd_member(index, spot, (point, engage));
            // The calf's draw lands on its mother's next wander, as the original writes it.
            let next = draw(self);
            if let Some(p) = self.herds.herds[at].position(mother) {
                self.herds.herds[at].members[p].wander_at = next;
            }
        }
        assert!(taken_count <= MEMBERS_MAX, "a spot per calf at most");
        assert!(x_low <= x_high || side == 0, "a box round the tile");
    }

    /// The calf of `mother` with the lowest id above `after`, in whichever herd it is: the next
    /// of her vector (`+0xb8`) from its last.
    fn next_calf(&self, mother: u32, after: Option<u32>) -> Option<Member> {
        assert!(mother != NO_UNIT, "a unit's calves");
        let members = self.herds.all().iter().flat_map(|herd| herd.members());
        let calf = members
            .filter(|m| m.mother == mother && after.is_none_or(|last| m.id > last))
            .min_by_key(|m| m.id)
            .copied();
        assert!(calf.is_none_or(|calf| calf.id != mother), "no animal is its own mother");
        calf
    }

    /// `FUN_005531c2(0, span)`: an offset into a rectangle's side, which is never inverted.
    fn span_draw(&mut self, span: i32) -> i32 {
        let span = u32::try_from(span).expect("a rectangle runs upward");
        let drawn = i32::try_from(self.random_integer(0, span)).expect("inside the span");
        assert!(drawn >= 0, "not negative");
        assert!(drawn.unsigned_abs() <= span, "inside the span");
        drawn
    }

    /// Whether a herd member may stand on `tile` (`FUN_0049cbb1`, a `__thiscall` on the herd,
    /// read from the disassembly at 0049cbb1): the tile is on the map and of a kind the unit's
    /// class passes (`class+0x5d6`), and every object listed on it (`RTSTile+8`) lets the unit
    /// by (its slot 18, `vtable+0x48`, which the port reads as its blockers and gates do,
    /// [`rts_engine::map::Map::blocked`] and [`World::gate_lets_through`]) and, being complex,
    /// is not a member of this herd (`FUN_004a00b0`) other than the unit's mother (`+0x1e4`) or
    /// a calf of the unit. That is not [`World::may_stand`]: neither the map's edge, nor a
    /// flier's pass, nor the shore's signed byte is asked; and the unit itself, listed on its
    /// own tile, is a member that is neither, so its own tile is refused.
    fn herd_may_stand(&self, at: usize, unit: &Unit, tile: (i32, i32)) -> bool {
        let (Ok(x), Ok(y)) = (u32::try_from(tile.0), u32::try_from(tile.1)) else { return false };
        let Some(ground) = self.map().tile(x, y) else { return false };
        let class = self.class_of(unit);
        if !class.passes[usize::from(ground.class)]
            || self.map().blocked(x, y, class.passes_trees)
            || !self.gate_lets_through(Some(unit), (x, y))
        {
            return false;
        }
        let herd = &self.herds.herds[at];
        let own = herd.position(unit.id).map(|p| herd.members[p]);
        let mother = own.map_or(NO_UNIT, |m| m.mother);
        let mut listed = crate::lookup::tile_units();
        let count = self.listed_on((x, y), &mut listed);
        let crowded = listed[..count].iter().any(|slot| {
            let other = &self.units()[crate::map::index(*slot)];
            let member = herd.position(other.id).map(|p| herd.members[p]);
            member.is_some_and(|m| m.id != mother && m.mother != unit.id)
        });
        assert!(x < self.map().side() && y < self.map().side(), "on the map");
        assert!(own.is_none() || herd.member_count > 0, "a member of a herd with members");
        !crowded
    }

    /// A wanderer's goal ([`World::issue_herd_goal`]): a location at `tile`, PrepareToMove.
    /// With `engage`, a wolf's (its kind stalks herds, `+0x86`), it may fight on the way (the
    /// goal's no-engage byte is the byte's `sete`, 0049d791 and 0049da17).
    fn send_herd_member(
        &mut self,
        index: u32,
        tile: (i32, i32),
        (point, engage): ((f32, f32), bool),
    ) -> bool {
        let (Ok(x), Ok(y)) = (u16::try_from(tile.0), u16::try_from(tile.1)) else { return false };
        // The wander goal's height is 0: its point's third float is never set (0049d5f7).
        let point = crate::behavior::Point::exact(point.0, point.1, 0.0);
        let target = crate::behavior::Target::Location {
            x,
            y,
            point,
            facing: crate::behavior::Facing::NONE.with_engage(engage),
        };
        let sent = self.issue_herd_goal(index, target, crate::behavior::action::PREPARE_TO_MOVE);
        assert!(!sent || self.units()[crate::map::index(index)].goal.is_some(), "a goal given");
        assert!(tile.0 >= 0 && tile.1 >= 0, "a tile");
        sent
    }

    /// A wander point inside `tile` (0049d732 and 0049d9b8): on each axis, x first, the tile
    /// loaded as an integer plus the draw `FUN_005531a8(0.01, 0.99)` left on the stack, the sum
    /// stored.
    fn wander_point(&mut self, tile: (i32, i32)) -> (f32, f32) {
        let axis = |world: &mut Self, value: i32| {
            let drawn = world.random_range_unrounded(POINT_LOW, POINT_HIGH);
            let whole = X87::load_double(f64::from(value));
            (whole + drawn).store()
        };
        let x = axis(self, tile.0);
        let y = axis(self, tile.1);
        assert!(f64::from(x) > f64::from(tile.0), "inside the tile");
        assert!(f64::from(y) < f64::from(tile.1 + 1), "inside the tile");
        (x, y)
    }

    /// `IssueUnitGoalAndAction_0049de9d`: a living, unfrozen unit on the map is given a goal at
    /// `target`, replacing its own (`PushUnitGoal_005f05bd`), and enters `action`. Returns
    /// whether it was. **[port]** A unit no script drives takes nothing: of the game's files every
    /// class that moves has a script the port runs whole (`world_builder::scripts`'s test
    /// `only_still_classes_have_no_script`), so no animal is without one.
    pub(crate) fn issue_herd_goal(
        &mut self,
        index: u32,
        target: crate::behavior::Target,
        action: u16,
    ) -> bool {
        let given = self.issue_herd_goal_kept(index, target, action, false);
        assert!(!given || !self.units()[crate::map::index(index)].frozen, "only the able");
        given
    }

    /// [`World::issue_herd_goal`], with `keep` the unit's own goal waiting behind the new one
    /// (`IssueUnitGoalAndAction_0049de9d`'s third argument, `PushUnitGoal_005f05bd`'s `keep`).
    pub(crate) fn issue_herd_goal_kept(
        &mut self,
        index: u32,
        target: crate::behavior::Target,
        action: u16,
        keep: bool,
    ) -> bool {
        let unit = self.units()[crate::map::index(index)];
        let able = unit.alive && unit.hit_points > 0 && !unit.frozen && !unit.held;
        if !able || !self.scripted(index) {
            return false;
        }
        // Every goal a herd makes is marked a player's (`+0x1c` 1 at all eight callers of
        // 0049de9d: 0049cb68, 0049cf4b, 0049d1a5, 0049d796, 0049da1c, 0049f2a1, 0049f55c,
        // 0049fb83).
        let goal = crate::behavior::Goal { target, player: true, attempts: 0 };
        self.push_goal(index, goal, keep);
        self.enter(index, action);
        assert!(self.units()[crate::map::index(index)].goal.is_some(), "a goal given");
        assert!(able, "only the able");
        true
    }
}

/// A signed word as saves keep it, bit for bit, and back.
fn unsigned(value: i32) -> u32 {
    let word = u32::from_ne_bytes(value.to_ne_bytes());
    assert_eq!(word.to_ne_bytes(), value.to_ne_bytes(), "the same bits");
    word
}

fn signed(word: u32) -> i32 {
    let number = i32::from_ne_bytes(word.to_ne_bytes());
    assert_eq!(number.to_ne_bytes(), word.to_ne_bytes(), "the same bits");
    number
}

impl Joining {
    /// The waiting animal as saves and the checksum keep it: four words.
    pub(crate) fn words(&self, out: &mut dyn FnMut(u32)) {
        [self.id, self.mother, self.size.to_bits(), self.grow_at].iter().for_each(|w| out(*w));
        assert!(self.id != NO_UNIT, "a unit waits");
        assert!(self.size > 0.0 && self.size <= GROWN, "a size factor");
    }

    /// A waiting animal from its four words, `None` when they do not describe one.
    pub(crate) fn from_words(words: [u32; 4]) -> Option<Joining> {
        let size = f32::from_bits(words[2]);
        let joining = Joining { id: words[0], mother: words[1], size, grow_at: words[3] };
        if joining.id == NO_UNIT || !(size > 0.0 && size <= GROWN) {
            return None;
        }
        assert!(joining.size > 0.0, "checked above");
        assert!(joining.id != NO_UNIT, "checked above");
        Some(joining)
    }
}

/// Words in a herd's fixed part as saves and the checksum keep it ([`Herd::words`]).
pub(crate) const HERD_WORDS: usize = 21;

impl Herd {
    /// The herd as saves and the checksum keep it: its fixed part ([`HERD_WORDS`] words), then
    /// each member ([`MEMBER_WORDS`] words) and each point (two words).
    pub(crate) fn words(&self, out: &mut dyn FnMut(u32)) {
        let flags = u32::from(self.breeds) | u32::from(self.active) << 1;
        let fixed: [u32; HERD_WORDS] = [
            u32::from(self.owner) | u32::from(self.mode) << 8 | u32::from(self.kind) << 16,
            u32::from(self.id)
                | u32::from(self.member_count) << 16
                | u32::from(self.point_count) << 24,
            u32::from(self.area) | flags << 16,
            self.leader,
            self.threat,
            unsigned(self.threat_tile.0),
            unsigned(self.threat_tile.1),
            unsigned(self.roam.0),
            unsigned(self.roam.1),
            unsigned(self.roam.2),
            unsigned(self.roam.3),
            self.growing,
            self.size_maximum,
            unsigned(self.join_squared),
            self.birth_at,
            self.stalk_at,
            self.due,
            self.hunt_at,
            self.chase_until,
            0,
            0,
        ];
        fixed.iter().for_each(|w| out(*w));
        for m in self.members() {
            [m.id, m.size.to_bits(), m.wander_at, m.grow_at, m.mother].iter().for_each(|w| out(*w));
        }
        for p in self.points() {
            out(unsigned(p.0));
            out(unsigned(p.1));
        }
        assert!(usize::from(self.member_count) <= MEMBERS_MAX, "a bounded herd");
        assert!(usize::from(self.point_count) <= MEMBERS_MAX, "a bounded set");
    }

    /// A herd from its fixed part, members and points, as [`Herd::words`] wrote them; `None`
    /// when they do not describe one (a count past its bound, points out of order, a size
    /// factor past 1, a member with no id).
    pub(crate) fn from_words(
        fixed: &[u32; HERD_WORDS],
        next: &mut dyn FnMut() -> Option<u32>,
    ) -> Option<Herd> {
        let mut herd = Herd::EMPTY;
        let (word0, word1, word2) = (fixed[0], fixed[1], fixed[2]);
        herd.owner = u8::try_from(word0 & 0xff).ok()?;
        herd.mode = u8::try_from(word0 >> 8 & 0xff).ok()?;
        herd.kind = u16::try_from(word0 >> 16).ok()?;
        herd.id = u16::try_from(word1 & 0xffff).ok()?;
        herd.member_count = u8::try_from(word1 >> 16 & 0xff).ok()?;
        herd.point_count = u8::try_from(word1 >> 24).ok()?;
        herd.area = u16::try_from(word2 & 0xffff).ok()?;
        (herd.breeds, herd.active) = (word2 >> 16 & 1 == 1, word2 >> 17 & 1 == 1);
        (herd.leader, herd.threat) = (fixed[3], fixed[4]);
        herd.threat_tile = (signed(fixed[5]), signed(fixed[6]));
        let r = &fixed[7..11];
        herd.roam = (signed(r[0]), signed(r[1]), signed(r[2]), signed(r[3]));
        (herd.growing, herd.size_maximum) = (fixed[11], fixed[12]);
        herd.join_squared = signed(fixed[13]);
        (herd.birth_at, herd.stalk_at, herd.due) = (fixed[14], fixed[15], fixed[16]);
        (herd.hunt_at, herd.chase_until) = (fixed[17], fixed[18]);
        let bounded = usize::from(herd.member_count) <= MEMBERS_MAX
            && usize::from(herd.point_count) <= MEMBERS_MAX
            && word2 >> 18 == 0
            && herd.mode <= KILLED
            && herd.roam.0 <= herd.roam.2
            && herd.roam.1 <= herd.roam.3;
        if !bounded {
            return None;
        }
        for m in 0..usize::from(herd.member_count) {
            let (id, size) = (next()?, f32::from_bits(next()?));
            let member = Member { id, size, wander_at: next()?, grow_at: next()?, mother: next()? };
            if id == NO_UNIT || !(size > 0.0 && size <= GROWN) {
                return None;
            }
            herd.members[m] = member;
        }
        for p in 0..usize::from(herd.point_count) {
            herd.points[p] = (signed(next()?), signed(next()?));
        }
        let points = &herd.points[..usize::from(herd.point_count)];
        if !points.windows(2).all(|w| w[0] < w[1]) || (herd.member_count == 0 && points.is_empty())
        {
            return None;
        }
        assert!(usize::from(herd.member_count) <= MEMBERS_MAX, "checked above");
        assert!(herd.points().len() == usize::from(herd.point_count), "checked above");
        Some(herd)
    }
}

impl World<'_> {
    /// Folds the herds into `digest`: the count and the last id, then every herd's words; a
    /// world that never had a herd leaves the digest as it was.
    pub(crate) fn hash_herds(&self, digest: u64) -> u64 {
        if self.herds.count == 0 && self.herds.last_id == 0 && self.herds.pending_count == 0 {
            return digest;
        }
        let mut hash = digest;
        let mut fold = |word: u32| {
            for byte in word.to_le_bytes() {
                hash = (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3);
            }
        };
        fold(u32::from(self.herds.count) | u32::from(self.herds.last_id) << 16);
        for herd in self.herds.all() {
            herd.words(&mut fold);
        }
        fold(u32::from(self.herds.pending_count));
        for waiting in self.herds.pending() {
            waiting.words(&mut fold);
        }
        assert!(usize::from(self.herds.count) <= HERDS_MAX, "a bounded table");
        assert!(self.herds.count > 0 || self.herds.all().is_empty());
        hash
    }
}

/// Reads `dbanimals` (`FUN_004cf22e`) into `out`, in table order; returns how many records,
/// at most [`ANIMALS_MAX`]: a table with more is refused.
pub fn load_animals(file: &[u8], out: &mut [Animal; ANIMALS_MAX]) -> Result<usize, db::Error> {
    use db::generated::dbanimals::{RECORD_BYTES, Row};
    let table = db::Table::parse(file, RECORD_BYTES)?;
    let mut count = 0usize;
    for position in 0..table.count() {
        if count == ANIMALS_MAX {
            return Err(db::Error::TooManyRecords);
        }
        let row = Row::new(table.record(position).expect("in range")).expect("whole records");
        out[count] = Animal::from_row(&row);
        count += 1;
    }
    assert!(count <= ANIMALS_MAX, "a bounded table");
    assert!(count as u64 <= u64::from(table.count()), "a record each");
    Ok(count)
}

#[cfg(test)]
pub(crate) mod tests {
    extern crate std;
    use super::*;
    use crate::world::tests::Fixture;
    use rts_engine::random::Random;

    /// The deer's class, family 17, added to the fixture's as object 5.
    const DEER: u16 = 5;

    fn deer_record(index: i32) -> Animal {
        Animal {
            index,
            object: i32::from(DEER),
            size_minimum: 8,
            size_maximum: 8,
            breeds: true,
            breed_minimum: 100_000,
            breed_maximum: 100_000,
            hunt_minimum: 250_000,
            hunt_maximum: 410_000,
            roam_minimum: 2,
            roam_maximum: 2,
            wander_minimum: 50_000,
            wander_maximum: 180_000,
            stalk_minimum: 120_000,
            stalk_maximum: 260_000,
            newborn_size: 0.5,
            growth: 0.005,
            growth_milliseconds: 4000,
            join_distance: 20,
            ..Animal::default()
        }
    }

    pub(crate) fn with_deer(body: impl FnOnce(&mut World<'_>)) {
        let mut fixture = Fixture::new();
        let mut deer = fixture.classes[1];
        deer.family = 0x11;
        deer.attack = 0.0;
        fixture.classes.push(deer);
        assert_eq!(fixture.classes.len(), usize::from(DEER) + 1, "object 5");
        let mut storage = std::vec![Herd::EMPTY; HERDS_MAX];
        let records = [deer_record(0)];
        let mut world = fixture.world(11);
        world.set_animals(&records, &mut storage);
        body(&mut world);
    }

    /// Every animal of a player is assigned a herd, the last of its list first, more of them than
    /// are taken at a time: 1,100, the list's last in the first herd and its first in the last.
    #[test]
    fn a_crowd_of_animals_is_assigned_whole() {
        let mut fixture = Fixture::new();
        fixture.make_room(2048);
        let mut deer = fixture.classes[1];
        (deer.family, deer.attack) = (0x11, 0.0);
        fixture.classes.push(deer);
        let mut storage = std::vec![Herd::EMPTY; HERDS_MAX];
        let records = [deer_record(0)];
        let mut world = fixture.world(11);
        world.set_animals(&records, &mut storage);
        let mut spawned = |_| world.spawn(0, DEER, 3.5, 3.5, None).unwrap();
        let made: std::vec::Vec<u32> = (0..1_100).map(&mut spawned).collect();
        let listed = world.owner_list(0).map(|slot| world.units()[crate::map::index(slot)].id);
        let ids: std::vec::Vec<u32> = listed.filter(|id| made.contains(id)).collect();
        assert_eq!(ids.len(), 1_100, "all listed");
        world.assign_herds(0);
        assert!(ids.iter().all(|id| world.herd_of(*id).is_some()), "each in a herd");
        assert_eq!(world.herd_of(ids[1_099]), Some(0), "the last first");
        let herds = world.herds().all().len();
        assert_eq!(world.herd_of(ids[0]), Some(herds - 1), "the first last");
    }

    /// A herd more than there is room for stops the game: the animal does not stay alone.
    #[test]
    #[should_panic(expected = "the herds are full: 1024, 1024 fit")]
    fn a_herd_too_many_stops_the_game() {
        with_deer(|world| {
            let deer = world.spawn(0, DEER, 3.5, 3.5, None).unwrap();
            for (herd, id) in world.herds.herds.iter_mut().zip(1u16..) {
                (herd.id, herd.owner, herd.member_count) = (id, 1, 1);
                herd.members[0].id = 1_000_000 + u32::from(id);
            }
            world.herds.count = u16::try_from(HERDS_MAX).unwrap();
            world.assign_herds(0);
            assert!(world.herd_of(deer).is_none(), "alone");
        });
    }

    /// A table of as many animal records as the port keeps is read, and one of more is refused.
    #[test]
    fn a_table_of_too_many_animals_is_refused() {
        use db::generated::dbanimals::RECORD_BYTES;
        let read = |records: usize| {
            let mut file = std::vec![0u8; 4 + records * crate::map::index(RECORD_BYTES)];
            file[..4].copy_from_slice(&u32::try_from(records).unwrap().to_le_bytes());
            load_animals(&file, &mut [Animal::default(); ANIMALS_MAX])
        };
        assert_eq!(read(ANIMALS_MAX), Ok(ANIMALS_MAX), "a full table");
        assert_eq!(read(ANIMALS_MAX + 1), Err(db::Error::TooManyRecords), "one more");
    }

    /// Each player's upkeep runs whole, in index order, before any unit's turn
    /// (`UpdateActiveUnits_00547aad` → `EEPlayer::UpdateUpkeep` 0055c802): player 2's herd,
    /// due this tick, draws in its upkeep, before player 1's airplane, a unit, enters
    /// HoldingPattern in its own turn and draws the way it circles (0x3f2).
    #[test]
    fn a_players_herd_draws_in_its_upkeep_before_an_airplane_holds() {
        use crate::behavior::{Behaviors, Stance};
        let mut fixture = Fixture::new();
        fixture.players = 3;
        let mut deer = fixture.classes[1];
        // On the script too, so that it idles and may wander.
        (deer.family, deer.attack, deer.behavior_group) = (0x11, 0.0, 1);
        fixture.classes.push(deer);
        let mut plane = fixture.classes[1];
        (plane.unit_class, plane.behavior_group, plane.can_fly) = (3, 1, true);
        (plane.maximum_velocity, plane.acceleration) = (0.5, 2.0);
        (plane.maximum_angular_velocity, plane.angular_acceleration) = (1.0, 4.0);
        (plane.flight_milliseconds, plane.air_traffic_kind) = (60_000, 1);
        fixture.classes.push(plane);
        let mut airport = fixture.classes[4];
        (airport.airport, airport.transport_capacity, airport.tile_size) = (true, 15, 2);
        (airport.resource_type, airport.tech_id, airport.air_traffic_kind) = (0, 0, 1);
        fixture.classes.push(airport);
        let script = concat!(
            "RequestLanding { AlwaysTrue true(HoldingPattern) } ",
            "HoldingPattern { AlwaysTrue true(HoldingPattern) }"
        );
        let load = |text: &[u8], storage| tai::load(text, &mut |_| None, storage).unwrap();
        let (mut a, mut t, mut c) = (
            std::vec![tai::Action::default(); 8],
            std::vec![tai::Transition::default(); 8],
            std::vec![0u16; 8],
        );
        let empty =
            load(b"", tai::Storage { actions: &mut a, transitions: &mut t, conditions: &mut c });
        let (mut a2, mut t2, mut c2) = (
            std::vec![tai::Action::default(); 8],
            std::vec![tai::Transition::default(); 8],
            std::vec![0u16; 8],
        );
        let flying = load(
            script.as_bytes(),
            tai::Storage { actions: &mut a2, transitions: &mut t2, conditions: &mut c2 },
        );
        let tables = [empty, flying];
        let stances = [Stance::default()];
        let mut world = fixture.world(3);
        world.set_behaviors(Behaviors { tables: &tables, stances: &stances });
        let records = [deer_record(0)];
        let mut storage = std::vec![Herd::EMPTY; HERDS_MAX];
        world.set_animals(&records, &mut storage);
        world.spawn(1, 7, 7.0, 7.0, None).unwrap();
        for (x, y) in [(3.5, 3.5), (4.5, 3.5), (3.5, 4.5)] {
            world.spawn(2, DEER, x, y, None).unwrap();
        }
        world.assign_herds(2);
        assert_eq!(world.herds().all().len(), 1, "player 2's herd");
        assert_eq!(world.herds().all()[0].owner, 2, "a player's herd");
        let plane = world.spawn(1, 6, 6.5, 3.5, None).unwrap();
        world.step();
        let index = world.index_of(plane).unwrap();
        world.enter(index, crate::behavior::aircraft::flight::REQUEST_LANDING);
        let herd = &mut world.herds.herds[0];
        (herd.due, herd.active) = (0, true);
        let members = usize::from(herd.member_count);
        herd.members[..members].iter_mut().for_each(|m| m.wander_at = 0);
        world.trace_draws(true);
        world.step();
        let empty = crate::draws::Draw { tick: 0, file: "", line: 0, count: 0, state: 0 };
        let mut draws = [empty; crate::draws::DRAWS_MAX];
        let (count, _) = world.take_draws(&mut draws);
        let drawn = &draws[..count as usize];
        let at = |file: &str| drawn.iter().position(|d| d.file.ends_with(file));
        let (herd, holding) = (at("herds.rs"), at("airports.rs"));
        assert!(herd.is_some() && holding.is_some(), "both drew: {drawn:?}");
        assert!(herd < holding, "the upkeep's draws first: {drawn:?}");
    }

    /// A mother's two calves follow her, the first born first: past 0.79 of its size it draws
    /// tiles round hers (x then y, at most five) until one she may stand on, which is any but her
    /// own, the younger calf's tile too; then its point and her next wander. The younger, too
    /// small to roam, draws its point and her wander after it.
    #[test]
    fn calves_follow_their_mother_the_first_born_first() {
        with_deer(|world| {
            let ids = [(6.5, 6.5), (3.5, 3.5), (5.5, 5.5)]
                .map(|(x, y)| world.spawn(0, DEER, x, y, None).unwrap());
            let herd = &mut world.herds.herds[0];
            herd.member_count = 3;
            for (m, (size, mother)) in
                [(1.0, NO_UNIT), (0.9, ids[0]), (0.5, ids[0])].into_iter().enumerate()
            {
                herd.members[m] = Member { id: ids[m], size, mother, ..Member::default() };
            }
            world.herds.count = 1;
            let mut beside_the_younger = 0;
            for round in 0..40 {
                let mut expected = Random::with_state(world.random_state());
                for _ in 0..CALF_TRIES {
                    let tile = (5 + expected.integer(0, 2), 5 + expected.integer(0, 2));
                    beside_the_younger += u32::from(tile == (5, 5));
                    if tile != (6, 6) {
                        break;
                    }
                }
                let mut next = 0;
                for _ in 0..2 {
                    let _ = (expected.range(0.01, 0.99), expected.range(0.01, 0.99));
                    next = expected.integer(0, 1000);
                }
                world.calves_follow(0, (ids[0], (6, 6)), false, |world| {
                    world.random_integer(0, 1000)
                });
                assert_eq!(world.random_state(), expected.state(), "round {round}");
                let wander_at = world.herds().all()[0].members()[0].wander_at;
                assert_eq!(i64::from(wander_at), i64::from(next), "the younger's draw is last");
            }
            assert!(beside_the_younger > 0, "some round drew the younger calf's tile");
        });
    }

    /// A calf that joined another herd than its mother's, hers having taken no one where it was
    /// born, still follows her: as NeoEE's code does at tick 5331 of the people's game 73014,
    /// where the port left it idle.
    #[test]
    fn a_calf_of_another_herd_follows_its_mother() {
        with_deer(|world| {
            let ids = [(6.5, 6.5), (3.5, 3.5), (5.5, 5.5)]
                .map(|(x, y)| world.spawn(0, DEER, x, y, None).unwrap());
            let member =
                |id: u32, size: f32, mother: u32| Member { id, size, mother, ..Member::default() };
            world.herds.herds[0].member_count = 1;
            world.herds.herds[0].members[0] = member(ids[0], 1.0, NO_UNIT);
            world.herds.herds[1].member_count = 2;
            world.herds.herds[1].members[0] = member(ids[1], 1.0, NO_UNIT);
            world.herds.herds[1].members[1] = member(ids[2], 0.5, ids[0]);
            world.herds.count = 2;
            let mut expected = Random::with_state(world.random_state());
            let _ = (expected.range(0.01, 0.99), expected.range(0.01, 0.99));
            let next = expected.integer(0, 1000);
            world.calves_follow(0, (ids[0], (6, 6)), false, |world| world.random_integer(0, 1000));
            assert_eq!(world.random_state(), expected.state(), "her calf alone is sent");
            let wander_at = world.herds().all()[0].members()[0].wander_at;
            assert_eq!(i64::from(wander_at), i64::from(next), "her next wander");
        });
    }

    /// A herd in state 11 (every member off the map, `crate::herd_leaving`) loses its units in
    /// its owner's upkeep, due or not, as stranded units die (`KillHerdUnits` 00557535): no body,
    /// no statistic counted.
    #[test]
    fn a_herd_that_has_left_loses_its_units() {
        with_deer(|world| {
            let ids =
                [(3.5, 3.5), (4.5, 3.5)].map(|(x, y)| world.spawn(0, DEER, x, y, None).unwrap());
            world.assign_herds(0);
            assert_eq!(world.herds().all().len(), 1, "one herd");
            world.update_herds();
            assert!(ids.iter().all(|id| world.unit(*id).is_some_and(|u| u.alive)), "calm");
            world.herds.herds[0].mode = KILLED;
            world.herds.herds[0].due = u32::MAX;
            world.update_herds();
            assert!(ids.iter().all(|id| !world.unit(*id).is_some_and(|u| u.alive)), "killed");
            let lost = world.player(0).map(|p| p.statistics.last(crate::statistics::UNITS_LOST));
            assert_eq!(lost, Some(0), "no statistic counts them");
        });
    }

    /// Every goal a herd makes is marked a player's (`+0x1c`), and only a kind that stalks herds
    /// may fight on its way (`+0x30`, the `sete` of its `+0x86`).
    #[test]
    fn a_wanderers_goal_is_a_players() {
        crate::behavior::tests::with_script_and(
            0,
            |_| {},
            |world| {
                let id = world.spawn(1, 1, 5.5, 6.5, None).unwrap();
                let index = world.index_of(id).unwrap();
                world.step();
                for engage in [false, true] {
                    assert!(world.send_herd_member(index, (9, 6), ((9.25, 6.5), engage)));
                    let goal = world.unit(id).unwrap().goal;
                    assert!(goal.player, "a player's");
                    let crate::behavior::Target::Location { facing, .. } = goal.target else {
                        unreachable!("a location")
                    };
                    assert_eq!(facing, crate::behavior::Facing::NONE.with_engage(engage));
                }
            },
        );
    }

    /// Three deer side by side make one herd, the last in the world's list founding it: the
    /// herd's birth time and size, then for each member its next wander and the margin of the
    /// rebuilt point set, eight draws in that order (`JoinOrCreateHerd_00554bfd`,
    /// `EEHerd::EEHerd_0049c73c`, `FUN_0049c882`, `EEHerd::AddPoint`).
    #[test]
    fn three_deer_make_one_herd_in_eight_draws() {
        with_deer(|world| {
            let ids = [(3.5, 3.5), (4.5, 3.5), (3.5, 4.5)]
                .map(|(x, y)| world.spawn(0, DEER, x, y, None).unwrap());
            let mut expected = Random::with_state(world.random_state());
            world.assign_herds(0);
            let birth = expected.integer_stored(100_000, 100_000);
            let _size = expected.integer_stored(8, 8);
            let mut wander = [0; 3];
            let mut margin = 0;
            for w in &mut wander {
                *w = expected.integer_stored(50_000, 180_000);
                margin = expected.integer_stored(0, 2);
            }
            assert_eq!(world.random_state(), expected.state(), "eight draws in order");
            let herds = world.herds().all();
            assert_eq!(herds.len(), 1, "one herd");
            let herd = herds[0];
            assert_eq!((herd.birth_at, herd.size_maximum), (unsigned(birth), 8));
            let members: std::vec::Vec<u32> = herd.members().iter().map(|m| m.id).collect();
            assert_eq!(members, [ids[2], ids[1], ids[0]], "from the list's back");
            assert_eq!(herd.members()[0].wander_at, unsigned(wander[0]), "from time 0");
            assert_eq!(herd.points(), &[(3, 3), (3, 4), (4, 3)], "the members' tiles");
            assert_eq!(
                herd.roam,
                ((3 - margin).max(0), (3 - margin).max(0), 4 + margin, 4 + margin)
            );
            assert_eq!(herd.leader, ids[2], "the first with the most hit points");
        });
    }

    /// The editor's test play gathers the file's loose animals as it starts
    /// (`LoadDefaultScenarioIntoWorld_0065f6cd`, `AssignHerds` 005560c3 for player 0); any other
    /// start on a file leaves them in no herd.
    #[test]
    fn only_a_test_play_gathers_the_files_loose_animals() {
        for (editor, herds) in [(false, 0), (true, 1)] {
            with_deer(|world| {
                for (x, y) in [(3.5, 3.5), (4.5, 3.5), (3.5, 4.5)] {
                    world.spawn(0, DEER, x, y, None).unwrap();
                }
                world.set_editor_test_play(editor);
                world.start_loaded_game(&[]);
                assert_eq!(world.herds().all().len(), herds, "from the editor: {editor}");
            });
        }
    }

    /// A herd member's stand test (`FUN_0049cbb1`) refuses any tile a member of its herd is
    /// listed on, its own included, but not one its mother or its calf stands on, and asks
    /// neither the map's edge nor anything but the tile's kind and the objects on it.
    #[test]
    fn a_herd_member_may_not_stand_where_its_herd_stands() {
        with_deer(|world| {
            let ids = [(3.5, 3.5), (4.5, 3.5), (3.5, 4.5)]
                .map(|(x, y)| world.spawn(0, DEER, x, y, None).unwrap());
            world.assign_herds(0);
            let unit = world.unit(ids[0]).copied().expect("a deer");
            assert!(!world.herd_may_stand(0, &unit, (3, 3)), "its own tile");
            assert!(!world.herd_may_stand(0, &unit, (4, 3)), "another member's");
            assert!(world.herd_may_stand(0, &unit, (5, 5)), "a free tile");
            assert!(world.herd_may_stand(0, &unit, (0, 5)), "the map's edge is not asked");
            assert!(!world.herd_may_stand(0, &unit, (-1, 5)), "off the map");
            let position = world.herds.herds[0].position(ids[1]).expect("a member");
            world.herds.herds[0].members[position].mother = ids[0];
            assert!(world.herd_may_stand(0, &unit, (4, 3)), "its calf's");
            let calf = world.unit(ids[1]).copied().expect("a deer");
            assert!(world.herd_may_stand(0, &calf, (3, 3)), "its mother's");
        });
    }

    /// Trigger class attribute 40 (`FUN_005b80ff`): subtracting 1 from the deer's roaming flag
    /// (1 at the start) stills player 0's deer herd (`+0xf9`) and its stats (`+0x160`); player 1's
    /// herd of deer keeps roaming; a percentage above 0 adds 1, roaming again.
    #[test]
    fn class_attribute_40_stills_and_frees_a_players_herds() {
        with_deer(|world| {
            world.spawn(0, DEER, 3.5, 3.5, None).unwrap();
            world.spawn(0, DEER, 4.5, 3.5, None).unwrap();
            world.assign_herds(0);
            world.spawn(1, DEER, 7.5, 6.5, None).unwrap();
            world.assign_herds(1);
            let active = |world: &World<'_>, owner: u8| {
                world.herds().all().iter().find(|h| h.owner == owner).unwrap().active
            };
            assert!(active(world, 0) && active(world, 1), "herds start active");
            world.change_class_attribute((0, DEER), 40, (1, 1), false);
            assert!(world.kind(0, DEER).herds_still, "the flag cleared");
            assert!(!active(world, 0), "player 0's herd stilled");
            assert!(active(world, 1), "player 1's herd untouched");
            world.change_class_attribute((0, DEER), 40, (0, 75), true);
            assert!(!world.kind(0, DEER).herds_still, "a percentage adds one");
            assert!(active(world, 0), "roaming again");
        });
    }

    /// A member that dies leaves its herd with no draw; the last one's death empties the point
    /// set through `EEHerd::AddPoint`, with its margin's draw, and the herd is deleted.
    #[test]
    fn the_last_member_dying_ends_the_herd() {
        with_deer(|world| {
            let first = world.spawn(0, DEER, 3.5, 3.5, None).unwrap();
            let second = world.spawn(0, DEER, 4.5, 3.5, None).unwrap();
            world.assign_herds(0);
            assert_eq!(world.herds().all().len(), 1);
            let kill = |world: &mut World<'_>, id: u32| {
                let index = world.index_of(id).unwrap();
                world.unit_mut(index).hit_points = 0;
                world.kill(index);
            };
            let before = world.random_state();
            kill(world, first);
            assert_eq!(world.random_state(), before, "no draw while members remain");
            let herd = world.herds().all()[0];
            assert_eq!(herd.members().len(), 1);
            assert_eq!(herd.points().len(), 2, "the set stays as it was");
            let mut expected = Random::with_state(world.random_state());
            kill(world, second);
            let _ = expected.integer_stored(0, 2);
            assert_eq!(world.random_state(), expected.state(), "the emptied set's margin");
            assert!(world.herds().all().is_empty(), "the herd is deleted");
        });
    }

    /// An idle member past its next wander draws a tile in the roaming rectangle (x, then y),
    /// a point inside it, and its next wander from now; the sharks' kind then draws its hunt
    /// chance and next hunt check (`FUN_0049d5f7`, `FUN_0049f5ef`).
    #[test]
    fn an_idle_member_wanders_and_a_shark_herd_draws_its_hunt() {
        let mut fixture = Fixture::new();
        let mut shark = fixture.classes[1];
        shark.family = 0x11;
        fixture.classes.push(shark);
        let mut storage = std::vec![Herd::EMPTY; HERDS_MAX];
        let records = [deer_record(HUNTS_IN_STATE_9)];
        let mut world = fixture.world(5);
        world.set_animals(&records, &mut storage);
        let id = world.spawn(0, DEER, 5.5, 5.5, None).unwrap();
        world.assign_herds(0);
        world.step();
        let index = world.index_of(id).unwrap();
        world.unit_mut(index).action = crate::behavior::action::IDLE;
        world.herds.herds[0].members[0].wander_at = 0;
        let herd = &mut world.herds.herds[0];
        (herd.due, herd.active) = (0, true);
        let members = usize::from(herd.member_count);
        herd.members[..members].iter_mut().for_each(|m| m.wander_at = 0);
        world.herds.herds[0].chase_until = 0;
        let (x_min, y_min, x_max, y_max) = world.herds().all()[0].roam;
        let mut expected = Random::with_state(world.random_state());
        world.update_herds();
        let _ =
            (expected.integer_stored(0, x_max - x_min), expected.integer_stored(0, y_max - y_min));
        let _ = (expected.range(POINT_LOW, POINT_HIGH), expected.range(POINT_LOW, POINT_HIGH));
        let wander = expected.integer_stored(50_000, 180_000);
        let _ = expected.generate();
        let until = expected.integer_stored(250_000, 410_000);
        assert_eq!(world.random_state(), expected.state(), "the wander's and the hunt's draws");
        let herd = world.herds().all()[0];
        assert_eq!(herd.members()[0].wander_at, 50 + unsigned(wander), "from now");
        assert_eq!(herd.chase_until, 50 + unsigned(until));
        assert_eq!(herd.due, 1050, "a second later");
        assert!(x_min <= x_max && y_min <= y_max);
    }

    /// A wander point (0049d732, 0049d9b8): on each axis, x first, the tile loaded as an
    /// integer plus the draw `U(0.01, 0.99)` left unrounded on the stack, the sum stored once.
    #[test]
    fn a_wander_point_is_its_tile_plus_the_unrounded_draw() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(5);
        for tile in [(7, 9), (0, 3), (31, 30)] {
            let mut expected = Random::with_state(world.random_state());
            let point = world.wander_point(tile);
            let mut axis = |value: i32| {
                let drawn = expected.range_unrounded(POINT_LOW, POINT_HIGH);
                (X87::load_double(f64::from(value)) + drawn).store()
            };
            let (x, y) = (axis(tile.0), axis(tile.1));
            assert_eq!(point, (x, y), "the tile plus the draw, stored");
            assert_eq!(world.random_state(), expected.state(), "two draws");
        }
    }

    /// A herd's words read back as the same herd, and malformed words are refused.
    #[test]
    fn a_herd_reads_back_from_its_words() {
        let mut herd = Herd::EMPTY;
        herd.owner = 0;
        herd.kind = 3;
        herd.member_count = 2;
        herd.members[0] = Member { id: 7, size: 1.0, wander_at: 9, grow_at: 0, mother: NO_UNIT };
        herd.members[1] = Member { id: 8, size: 0.5, wander_at: 3, grow_at: 4, mother: 7 };
        herd.point_count = 2;
        herd.points[..2].copy_from_slice(&[(1, 2), (2, 1)]);
        herd.roam = (0, 0, 4, 4);
        let mut words = std::vec::Vec::new();
        herd.words(&mut |w| words.push(w));
        let fixed: [u32; HERD_WORDS] = words[..HERD_WORDS].try_into().unwrap();
        let mut rest = words[HERD_WORDS..].iter().copied();
        assert_eq!(Herd::from_words(&fixed, &mut || rest.next()), Some(herd));
        let mut bad = fixed;
        bad[1] |= 0xff << 16;
        let mut rest = words[HERD_WORDS..].iter().copied();
        assert_eq!(Herd::from_words(&bad, &mut || rest.next()), None, "too many members");
    }

    /// The hull's nearest point (`U2DPolygon<>::virtual_5` 0041553f): a vertex, or a foot on
    /// an edge's line beside the nearest vertex, truncated (`U2DPolygon<>::virtual_4`
    /// 00415461).
    #[test]
    fn the_nearest_hull_point_is_a_vertex_or_a_foot() {
        let square = [(0, 0), (4, 0), (4, 4), (0, 4)];
        assert_eq!(closest_on_hull(&square, (6, 2)), (4, 2), "a foot on the right edge");
        assert_eq!(closest_on_hull(&square, (7, 7)), (4, 4), "past the corner");
        assert_eq!(closest_on_hull(&[(2, 2)], (9, 9)), (2, 2), "a lone point");
        assert_eq!(closest_on_hull(&square, (4, 4)), (4, 4), "on a vertex, the point");
        // From (4, 4) toward (5, 3) and the edge down to (4, 0): the distance √2 times the
        // cosine 0.70710677 (f32) is just under 1, so y = 4 − 0.99999… truncates to 3.
        assert_eq!(project_on_edge((5, 3), 0.707_106_77, (4, 4), (4, 0)), (4, 3));
        // The line, not the edge: past its end, 4 − √74 truncates toward zero to −4.
        assert_eq!(project_on_edge((9, -3), 1.0, (4, 4), (4, 0)), (4, -4), "past the end");
        assert_eq!(project_on_edge((4, 0), 1.0, (4, 4), (4, 0)), (4, 0), "the other end");
    }
}
