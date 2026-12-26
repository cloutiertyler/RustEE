//! Saved games: the world's whole changing state as bytes, and back.
//!
//! A save holds what play changes: the tick and the random generator, every player, the queued
//! commands, the class stats research changed, every unit, the map's visibility counters, and
//! its vertex heights, which buildings flatten. What play never changes (the map's terrain, the
//! rules) is not saved: a save is
//! loaded into a world built from the same scenario and rules, which the header's shape checks.
//! Loading and running on must give exactly the checksums the original world gives.
//! Two exceptions follow the original: a unit whose path search was waiting at the save asks
//! for its path again on loading (`crate::paths`), so its search starts afresh; and the
//! sub-sector graph is cut afresh from what stands ([`rebuild_derived`]), as the original cuts
//! it on loading. Every other field, derived indexes included, a load restores or rebuilds as
//! unbroken play has it, which [`compare`] checks.
//!
//! Little-endian; `EESV`, a `u32` version, then the fields in the order [`save`] writes them.
//! The format is the port's own: the original's saved games load through [`crate::original`].

mod checks;
pub mod compare;
mod covered;
#[cfg(test)]
mod loaded_paths;

use crate::behavior::{Goal, Target};
use crate::classes::Class;
use crate::command::{Action, Command};
use crate::units::{Item, Order, QUEUE_MAX, Unit, WAYPOINTS_MAX};
use crate::unload_approach::UnloadEnds;
use crate::world::{PLAYER_COUNT_MAX, RESEARCHED_WORDS, STOCKPILE_SLOTS, World};

pub const MAGIC: [u8; 4] = *b"EESV";
pub const VERSION: u32 = 348;
/// The oldest version [`load`] still reads. Version 267 added the waypoints past a unit's own
/// (`crate::unit_paths`) after the searches, version 268 a message among the actions;
/// version 269 the fliers' points after the long paths (`crate::flight_path`); version 270 a
/// projectile's whole transformation (`crate::ballistic`); version 271 writes the attack groups
/// at the length of what they hold (`computer::groups::older`); version 272 moved the explorers
/// asked for into the personnel's pools and gave the wall managers more pairs
/// (`computer::older_explorers`); version 273 writes the computer players' requests and resource
/// centers at their length (`computer::older`); version 274 the passengers still awaited
/// after the fliers' points; version 275 an upgrade's time left as a float
/// (`read_upgrades`); version 276 the sources of the area effects listed and of the morale
/// kept after those awaited (`crate::areas`); version 278 the heights of the airplanes'
/// contact points after those; version 279 the defense timers of a computer player held from an
/// original's save (`computer::loaded`); version 280 the marks of unreachable targets past a
/// unit's own after the heights (`crate::given_up`), room for more points in a patrol group
/// and more units in a calamity (`read_patrols`, `read_afflicted`); version 282 gives a
/// player more attack groups (`computer::groups::older::LIMITED_GROUPS`), each with the orders
/// it has yet to run; version 283 the standing points of the waiting gather goals after the
/// marks (`crate::goal_queues`); version 284 each player's statistics' report times and its
/// civilization record's points, flags and name at the end (`player_records`); version 285
/// the points of contacts ended after the standing points (`Unit::contact_point`), then the
/// units made as copies (`Unit::copied`); version 286 the personnel's units no group took
/// after the pools (`Pool::pending`); version 287 each player's count of the units that keep
/// it in the game after the copies (`crate::keep_alive`), which an older save counts afresh;
/// version 288 a shot's record kept in the original's format and the shot as it landed
/// (`crate::shots::Kept`); version 289 a request's town, area and tile after its
/// sub-group's head, marked in the head (`Head::home`), which an older save has none of;
/// version 290 a gate's opening as the float it is ([`GATE_FLOAT`]); version 291 whether a
/// town patrol point is a stray (`crate::start::TownPoint::stray`); version 292 whether
/// each auto waypoint lets its unit fight on the way (`Chain::engages`), in its point's byte,
/// which in an older save says that none does; version 293 the swing of the finished Farms'
/// stalks after the players' keepers (`crate::farm_mesh::Sway`), upright in an older save,
/// and the player an area's sub-group is against
/// (`crate::computer::groups::Head::enemy`), its group's in an older save;
/// version 294 the height each patrol point was made at, after its id, which in an older save is
/// the ground's as it stands; version 295 where a heal goal's patient stood when it was made
/// (`Target::Heal`), 0, 0, 0 in an older save; version 296 the points patrol goals lead to
/// that their towns have deleted (`Target::Patrol`), which an older save has none of;
/// version 297 the town points killed as they were made, after the towns
/// (`crate::town_list::TownLists::dropped`), which an older save has none of; version 298
/// whether a unit's morale from buildings was counted before its first beat, in the counts'
/// spare bits (`Unit::houses_held`), clear in an older save, and after the unit managers' records
/// what a load counted twice (`crate::computer::records`), nothing in an older save;
/// version 299 the builders rebuilt buildings still count after the Farms' swings
/// (`Unit::builders_kept`), which an older save has none of; version 303 when each patrol point
/// was listed on its tile, after its height, 0 in an older save;
/// version 300 the ground of the Farms a levelling has reached, after their stalks'
/// swing (`crate::farm_ground`), which an older save has none of;
/// version 301 the dead a container still waits for (`Unit::awaited_dead`), just before the
/// sections that end the save, which an older save has none of; version 302
/// the last of a task's deleted target after its request's place, marked in the sub-group's
/// head (`computer::task_target`), which an older save has none of; version 304 each unload
/// goal's own water point and shore tile (`crate::unload_approach::UnloadEnds`), where an older
/// save has one pair a transport, which all its unload goals take; version 305 the airplanes
/// queued at the airports (`crate::air_queues`) after the dead awaited, which an older save
/// keeps on each airplane, one place at most, at its own airport; version 306 who holds a
/// fog image of each building, at the save's end (`crate::fog_images`), which an older save
/// leaves to the explored ground; version 307 a production queue's length past 254 in two
/// bytes more; version 308 the forest a computer player's guard post names
/// (`computer::location_object`), where an older save's post names nothing; version 309 more
/// than 255 enemies or structures in a sub-group's lists, their counts' high bytes where an older
/// save has zeros, and the crowds' and the makeup's after them when one passes 255
/// (`computer::groups`); shorter lists keep the words they had; version 310 up to 255
/// resource centers a player, in the words they always took (`computer::centers`), where an older
/// build stops at 96; version 312, in the spare byte of a Farm's swing, whether a dead one's
/// body is its graphic's model and its effect has ended (`crate::farm_mesh::Sway`), which an
/// older save's next update works out; version 313 a selection's count, a group's next rank
/// and a unit's rank and formation slot past 253 in two bytes more ([`group_word`]), where an
/// older build holds no more than 252 (`crate::group_move::MEMBERS_MAX`); version 314, after
/// the fog images, what a file's air traffic totals had besides
/// (`crate::traffic_load::AirLoaded`), only when they had anything; version 315 the reach
/// of a passenger's load and whether it left its own set (`crate::behavior::OwnSet`), which an
/// older save's passenger has as the one kept with its unit and as still in it; version 316,
/// after a shot's record, where its launcher stood when it was rebuilt
/// (`crate::shots::Source::rebuilt_at`), which an older save has nothing of; version 317,
/// after the air traffic totals, the old bodies of rebuilt units that somebody still names
/// (`crate::gone_bodies`), only when there are any; version 318,
/// after a unit's auto waypoints, those past its chain's own ([`FAR`], `crate::far_waypoints`),
/// only when it has some; version 319 the patrol points on the world's list
/// (`crate::unit_list`), each town's with its place, where an older save's are placed as it
/// loads, before every unit of their column; version 320, after the lowest corners, the tiles
/// whose water mark is not what their lowest corner says, only when there are any
/// ([`WATER_FOLLOWS`]); version 323 lets a town's patrol group have no point left;
/// version 327 lets an attack's recorded tile be that of a target indoors
/// (`crate::behavior::INDOORS`), which no older build expects; version 328 the area, choke
/// point, hill or cliff's area a computer player's post names (`computer::location_object`),
/// where an older save names nothing; version 330 says how a sub-group's request with no
/// slot left was emptied (`crate::computer::groups::Emptied`), which in an older save counts as
/// not filled, as the builds that wrote it had it; version 331 says of a Farm whether it
/// never had its stalks (`crate::farm_effects`); version 332 counts a goal queue as a
/// production queue, in two bytes past a byte's ([`LONG_QUEUE`]), where an older save's queue
/// held at most 255; version 333 names the group of each town, town's point and patrol's
/// copy (`World::name_older_groups`); version 334 keeps the tile a file gave a unit where its
/// position gives another (`crate::units::KeptTile`); version 336 the graphic a shot was
/// made with in the tick its class was given another (`crate::shots::Shot::made_graphic`), after
/// where its launcher stood, where an older save's shots have their class's; version 337 the
/// units a load stranded, while the unit managers' records are still to be built
/// (`crate::computer::records`), where an older save names none; version 338 keeps the
/// contagions' marks on a unit, which an older save's calamities set again as they load
/// (`World::mark_all_afflicted`); version 339 says of a building's rally attack whether a
/// load made it (`crate::rally::Rally::Attack`), and how many of an airport's commands one did
/// (`Unit::loaded_commands`), which an older save's were not; version 340 the units of the
/// saved groups the game's file held (`crate::saved_selections`), where an older save has none;
/// version 342 whether a patrol goal has no current point; version 343 the graphic a unit
/// was made with in the tick its class was given another (`crate::units::Unit::made_graphic`),
/// only of one that has it; and version 344 when each projectile came onto its tile
/// (`crate::unit_list::UnitList::stamp`), after all else on it in an older save, and where one
/// that a unit's waypoint was given up to was deleted (`Unit::blocker_tile`); and version 345
/// the idle each point of a player's own patrol was made in (`crate::patrol::Point::idle`),
/// the first one in an older save; version 346 whether a shot's launcher, rebuilt since,
/// was in high mode (`crate::shots::Source::gone_high`), which an older save's was not; and
/// version 347 how far below 0 a standing gate's hit points are (`Unit::sunk`), none in an older
/// save, the resource type a trigger gave a unit (`Unit::given_type`), also none, the axes a file
/// gave a unit, where no angles make them (`crate::file_axes`), also none, when the last goal of
/// each of an airport's queues was made (`Unit::goals_made`),
/// all at once in an older save, the record of the map a computer player's task at a place
/// names, not a tile of it (`computer::tasks::AREAS_VERSION`), the serial the rectangle areas
/// follow after them (`crate::record_serials`), 0 in an older save, the rectangle area of a
/// scenario's order, the attack groups' places past the first 253, some after a mark
/// (`computer::groups::FAR_PLACE`), how far a request counts too many units
/// (`computer::groups::Head::surplus`), the object a sub-group's point names
/// (`computer::groups::Head::point_object`), the count a citizen's load goal was made with
/// (`crate::behavior::OwnSet::count`), a rally's too, and the building a garrison's goal names that is not the one
/// holding it (`crate::behavior::Target::Garrison`), none of which an older save has,
/// and a patrol group's points as a count of 16 bits, each with whether it was killed, with
/// [`crate::unit_list::POINT_PLACES`] places for the points on the world's list, where an older
/// save has at most 64 points a group, a bit each after them, and fewer places.
/// The tiles explorations tried are a bit each, where an older save has a word each. Version 348
/// says which building queue a file had a request in, over the count in its word
/// (`crate::computer`'s `Request::list`), where an older save's stand in their types' own, and
/// which of a computer player's numbers are its file's record's alone
/// (`crate::computer::variables`), where an older save's are all played by, as the builds that
/// wrote it did.
pub const OLDEST: u32 = 266;
/// The first version that keeps the file's saved groups.
const LOADED_GROUPS_VERSION: u32 = 340;
/// The first version that keeps a garrison goal's own count, a rally's too.
const COUNTS_VERSION: u32 = 347;
/// The first version that keeps the tiles explorations tried a bit each.
const TRIED_BLOCKS_VERSION: u32 = 347;
/// The bit of a rally goal's tag that says its own count follows its words.
const COUNTED: u8 = 0x40;
/// The first version that keeps the contagions' marks on a unit (`Unit::afflictions`).
const MARKS_VERSION: u32 = 338;
/// The first version that says which commands and rally goals a load made
/// (`Unit::loaded_commands`).
const LOADED_VERSION: u32 = 339;
/// The bit of the byte that says which commands are timed that says `Unit::loaded_commands`
/// follows it.
const LOADED_COMMANDS: u8 = 0x80;
/// The first version that keeps when an airport's goals were made (`Unit::goals_made`), and the
/// bit of the same byte that says they follow.
const GOALS_MADE_VERSION: u32 = 347;
const GOALS_MADE: u8 = 0x40;
const _: () = assert!(crate::rally_timers::TIMERS < 7, "the timers leave the bits free");
/// Every contagion's mark (`World::afflictions`).
const AFFLICTIONS: u8 = 0x47;
/// The byte before a gate's opening kept as its float; 0 is a gate shut, and 1 to 5 are the
/// fifths a save before version 290 kept.
const GATE_FLOAT: u8 = 6;
/// The room of the two approach points a transport kept before version 304, x and y of each.
const UNLOAD_POINTS_BYTES: usize = 16;
const _: () = assert!(UNLOAD_POINTS_BYTES == 4 * size_of::<i32>(), "four words");
/// The first version that names the towns' patrol groups (`World::name_older_groups`).
const TOWN_GROUPS_VERSION: u32 = 333;
/// The first version with the personnel's units no group took (`Pool::pending`).
const PENDING_VERSION: u32 = 286;
/// The first version with each player's count of the units that keep it in (`crate::keep_alive`).
const KEEPERS_VERSION: u32 = 287;
/// The first version with when a projectile came onto its tile (`crate::unit_list`), and where
/// one that a unit's waypoint was given up to was deleted (`Unit::blocker_tile`).
const STAMPS_VERSION: u32 = 344;
/// The first version with the idles of the points of players' patrols.
const POINT_IDLES_VERSION: u32 = 345;
/// The first version with a gone launcher's high mode (`crate::shots::Source::gone_high`).
const GONE_HIGH_VERSION: u32 = 346;
/// The first version with patrol groups of any number of points (`crate::patrol::POINTS_MAX`),
/// and [`crate::unit_list::POINT_PLACES`] places for them on the world's list.
const LONG_PATROLS_VERSION: u32 = 347;
/// The most points a patrol group had before [`LONG_PATROLS_VERSION`].
const OLDER_PATROL_POINTS: u16 = 64;
/// The first version with the graphic a shot was made with (`Shot::made_graphic`).
const MADE_GRAPHIC_VERSION: u32 = 336;
/// The first version with a shot's kept record and landing (`crate::shots::Kept`).
const SHOTS_VERSION: u32 = 288;
/// The formation objects' bytes at the end of a save of a world that made none (version 160),
/// then an empty table of groups' two and each player's empty selection's count (version 137)
/// and its flag (version 149) and the unit it views (version 222), then the town lists' switch
/// and each player's three empty counts (version 183), the civilization timer's flags (version 198), and the players' empty
/// civilization lists and bought flags (version 215), and each player's records with an unnamed
/// civilization (version 284).
#[cfg(test)]
pub(crate) const FORMATION_BYTES: usize = 3
    + PLAYER_COUNT_MAX * PLAYER_RECORD_BYTES_UNNAMED
    + 2 * (PLAYER_COUNT_MAX * (1 + crate::formation_objects::SAVED_GROUPS)
        + crate::active_groups::GROUPS_MAX)
    + PLAYER_COUNT_MAX
    + 2
    + 6 * PLAYER_COUNT_MAX
    + 4 * (1 + 3 * PLAYER_COUNT_MAX)
    + 4
    + PLAYER_COUNT_MAX;
/// A player's records (version 284, [`player_records`]) when its civilization has no name: the
/// statistics' report times, the two counters, the two flags and the name's length.
pub(crate) const PLAYER_RECORD_BYTES_UNNAMED: usize =
    4 * crate::statistics::STATISTIC_COUNT + 4 + 4 + 2 + 2;
/// The highest lane a group move gives (`Unit::lane`: `_ftol(i / n · 4)` with `i < n`).
const LANE_MAX: u8 = 3;
/// The longest a priest's mana countdown may wait: 5000 ms after a share, or its class's
/// regeneration before the first (`crate::conversion`), never near this bound in the data.
const MANA_COUNTDOWN_MAX: i32 = 1_000_000;

/// The save tags of the airport's commands: one per command from 0 to 16, then clearing them
/// and Scramble.
const AIRPORT_COMMAND_TAG: u8 = 33;
const AIRPORT_COMMAND_MAX: u8 = 16;
/// How far from the map's corner a flier's waypoint may lie: past any map's side on either
/// side of it, plus a climb.
const POINT_MAX: f32 = 4096.0;
const CLEAR_AIRPORT_TAG: u8 = AIRPORT_COMMAND_TAG + AIRPORT_COMMAND_MAX + 1;
const SCRAMBLE_TAG: u8 = CLEAR_AIRPORT_TAG + 1;
/// Shift-queued orders (`Action::Queue`): this tag plus the order's kind (move, attack, attack
/// the ground, gather, construct, build, return to base, rally), with the plain order's words.
const QUEUE_TAG: u8 = SCRAMBLE_TAG + 1;
const QUEUE_KINDS: u8 = 8;
/// Return to base, smart farmers (the selection's first member, then the others), and a
/// passenger set down from its transport (version 77).
const RETURN_TO_BASE_TAG: u8 = QUEUE_TAG + QUEUE_KINDS;
const SMART_FARMERS_TAG: u8 = RETURN_TO_BASE_TAG + 1;
const UNLOAD_PASSENGER_TAG: u8 = SMART_FARMERS_TAG + 2;
/// The portrait's cancel of the items in production, and a flare (version 88).
const CANCEL_PRODUCTION_TAG: u8 = UNLOAD_PASSENGER_TAG + 1;
const FLARE_TAG: u8 = CANCEL_PRODUCTION_TAG + 1;
/// A game speed (version 97): the speed's bits.
const GAME_SPEED_TAG: u8 = FLARE_TAG + 1;
/// A gate built over five wall pieces (version 108).
const BUILD_GATE_TAG: u8 = GAME_SPEED_TAG + 1;
/// The interface's statistics (version 113): the clicks and the selections.
const REPORT_STATISTICS_TAG: u8 = BUILD_GATE_TAG + 1;
/// A drop-off at a drop site (version 121): the unit and the building.
const DROP_OFF_TAG: u8 = REPORT_STATISTICS_TAG + 1;
/// A chat line (version 123): its length in the first word, then its bytes after the words.
const CHAT_TAG: u8 = DROP_OFF_TAG + 1;
/// A selected unit of a player's move (version 124): the unit, the point's two words and the
/// yaw's, then the settings (a byte until version 148, two since).
const GROUP_MOVE_TAG: u8 = CHAT_TAG + 1;
/// A member of an order on the selection (version 124): the unit, the order's two words, then
/// the order's type and the marks.
const MEMBER_TAG: u8 = GROUP_MOVE_TAG + 1;
/// A member of a wall order: unit, start and end tiles packed, then the tech and the marks
/// (version 134).
const BUILD_WALL_TAG: u8 = MEMBER_TAG + 1;
/// The diplomacy form's change of a stockpile (version 140): the player, the resource and
/// whether it adds, then the amount.
const ADD_REMOVE_TAG: u8 = BUILD_WALL_TAG + 1;
const ATTACK_PLAYERS_TAG: u8 = ADD_REMOVE_TAG + 1;
/// A sort of the selection ahead of an order on it (version 149): the target, the order's
/// message type.
const SORT_SELECTION_TAG: u8 = ATTACK_PLAYERS_TAG + 1;
/// The shift mode entered or left (version 156): on, then the sender's clock.
const SHIFT_MODE_TAG: u8 = SORT_SELECTION_TAG + 1;
/// A change of the selection's formation object (version 160): the message, then the type or
/// the saved group.
const GROUP_FORMATION_TAG: u8 = SHIFT_MODE_TAG + 1;
/// The bare Delete key's delete of the selection's leader (version 168).
const DELETE_LEADER_TAG: u8 = GROUP_FORMATION_TAG + 1;
/// A cheat code and its argument, an epoch advanced and the whole map's sight toggled
/// (version 176).
const CHEAT_TAG: u8 = DELETE_LEADER_TAG + 1;
const INCREMENT_EPOCH_TAG: u8 = CHEAT_TAG + 1;
const WORLD_VISIBLE_TAG: u8 = INCREMENT_EPOCH_TAG + 1;
/// The original's train-or-research message on the selection (version 179): the named unit,
/// the tech, then five.
const PRODUCE_TAG: u8 = WORLD_VISIBLE_TAG + 1;
/// The original's building placement on the selection (version 179): the point's two `f32`
/// and the tech; the next tag with Shift.
const PLACE_BUILDING_TAG: u8 = PRODUCE_TAG + 1;
const PLACE_SHIFTED_TAG: u8 = PLACE_BUILDING_TAG + 1;
/// The host's civilization timer's message (version 198): 1 a warning, 0 the end.
const CIVILIZATION_TIMER_TAG: u8 = PLACE_SHIFTED_TAG + 1;
/// The in-game resignation (`EEMResign`, version 208), apart from a player's leaving (tag 0).
const CONCEDE_TAG: u8 = CIVILIZATION_TIMER_TAG + 1;
/// A part of the in-game civilization purchase (version 215): the player, the count and the
/// two marks, then the part's codes.
const CIVILIZATION_PURCHASE_TAG: u8 = CONCEDE_TAG + 1;
/// A part of a civilization request the host runs (version 219): the player, the count and
/// the three marks (first 1, last 2, the premade check 4), then the part's codes.
const CIVILIZATION_REQUEST_TAG: u8 = CIVILIZATION_PURCHASE_TAG + 1;
/// An airport's command timed longer (version 234): the airport and its queue.
const RALLY_TIMER_TAG: u8 = CIVILIZATION_REQUEST_TAG + 1;
/// The exact point of a click the next order names (version 235).
const CLICK_POINT_TAG: u8 = RALLY_TIMER_TAG + 1;
/// A selection gesture for the original's protocol (version 258): its message and value.
const GESTURE_TAG: u8 = CLICK_POINT_TAG + 1;
/// A save of the game, for a recording (version 263).
const GAME_SAVED_TAG: u8 = GESTURE_TAG + 1;
/// The original's message dropping a queued item, on the selection (version 268): the named
/// unit, the tech, then five.
const UNPRODUCE_TAG: u8 = GAME_SAVED_TAG + 1;
const TAG_END: u8 = UNPRODUCE_TAG + 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SaveError {
    /// The buffer is too small; the save needs at least this many bytes.
    Small { needed: u32 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoadError {
    NotASave,
    /// The save was made in a world of another shape (map, players, classes or unit room).
    Shape,
    Truncated,
    /// A value no saved world holds (an unknown tag, a count beyond its room).
    Malformed,
    Trailing,
}

/// Appends fields, counting what would not fit.
struct Writer<'a> {
    out: &'a mut [u8],
    at: usize,
}

impl Writer<'_> {
    fn put(&mut self, bytes: &[u8]) {
        if let Some(slot) = self.out.get_mut(self.at..self.at + bytes.len()) {
            slot.copy_from_slice(bytes);
        }
        self.at += bytes.len();
        assert!(bytes.len() <= 8, "fields are at most eight bytes");
        assert!(!bytes.is_empty());
    }
}

/// Reads fields; the first short read ends the load.
struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
    /// What the load refuses beside the fields' own ranges, kept as the save is read
    /// (`save::checks`); none for a reader of one record.
    checks: Option<&'a mut checks::Checks>,
    /// The queue the unit just read stands in at its airport and its stamp there, as a save
    /// before version 305 keeps them ([`read_air`]).
    queued: Option<(u8, u32)>,
    /// Where the unit just read has its waypoints past its chain's own, and how many
    /// ([`read_far`]).
    far: Option<(usize, usize)>,
}

impl Reader<'_> {
    /// The load's checks; only a whole save's reader asks for them.
    fn checks(&mut self) -> &mut checks::Checks {
        self.checks.as_deref_mut().expect("a whole save's reader")
    }

    /// The version of the save read, its second word; a part of one read alone has none.
    fn version(&self) -> u32 {
        let word = self.bytes.get(4..8).and_then(|word| word.try_into().ok());
        assert!(self.at <= self.bytes.len(), "read inside the bytes");
        word.map_or(0, u32::from_le_bytes)
    }

    fn take<const N: usize>(&mut self) -> Result<[u8; N], LoadError> {
        let field = self.bytes.get(self.at..self.at + N).ok_or(LoadError::Truncated)?;
        self.at += N;
        let mut array = [0u8; N];
        array.copy_from_slice(field);
        assert!(self.at <= self.bytes.len());
        Ok(array)
    }
    fn bool(&mut self) -> Result<bool, LoadError> {
        let [byte] = self.take::<1>()?;
        assert!(self.at >= 1);
        assert_eq!(self.bytes[self.at - 1], byte, "the byte just read");
        match byte {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(LoadError::Malformed),
        }
    }
    fn u32(&mut self) -> Result<u32, LoadError> {
        let value = u32::from_le_bytes(self.take()?);
        assert!(self.at >= 4 && self.at <= self.bytes.len());
        assert_eq!(self.bytes[self.at - 4..self.at], value.to_le_bytes(), "the bytes just read");
        Ok(value)
    }
    fn u16(&mut self) -> Result<u16, LoadError> {
        let value = u16::from_le_bytes(self.take()?);
        assert!(self.at >= 2 && self.at <= self.bytes.len());
        assert_eq!(self.bytes[self.at - 2..self.at], value.to_le_bytes(), "the bytes just read");
        Ok(value)
    }
    fn i32(&mut self) -> Result<i32, LoadError> {
        let value = i32::from_le_bytes(self.take()?);
        assert!(self.at >= 4 && self.at <= self.bytes.len());
        assert_eq!(self.bytes[self.at - 4..self.at], value.to_le_bytes(), "the bytes just read");
        Ok(value)
    }
    /// A finite float: no saved world holds anything else.
    fn f32(&mut self) -> Result<f32, LoadError> {
        let value = f32::from_bits(self.u32()?);
        if !value.is_finite() {
            return Err(LoadError::Malformed);
        }
        assert!(value.is_finite());
        assert!(self.at >= 4, "four bytes were read");
        Ok(value)
    }
}

/// The world's shape: a save loads only into a world of the same map, players and techs. The
/// classes and the projectiles' places (before version 347 the slots it started with, which no
/// reader needs) are the rooms of the build that saved, which [`read_shape`] only asks to fit: no reader compares a room of its own with the file's, or a build with more refuses every
/// save made before it.
fn shape(world: &World<'_>) -> [u32; 5] {
    assert!(world.rules.classes.len() * PLAYER_COUNT_MAX == world.stats.len());
    let shape = [
        world.map.side(),
        u32::from(world.player_count()),
        u32::try_from(world.rules.classes.len()).expect("bounded"),
        u32::try_from(crate::unit_list::PROJECTILE_PLACES).expect("a few places"),
        u32::try_from(world.rules.techs.len()).expect("bounded"),
    ];
    assert!(shape[0] > 0 && shape[1] > 0);
    shape
}

/// One shot, its words, then its flights and what its record keeps; returns its width.
fn shot(w: &mut Writer<'_>, shot: &crate::shots::Shot) -> usize {
    let before = w.at;
    let s = shot.source;
    let (px, py) = (shot.point.0.to_bits(), shot.point.1.to_bits());
    [s.id, shot.target, shot.due, shot.launched, s.x.to_bits(), s.y.to_bits(), px, py]
        .iter()
        .chain([shot.activation].iter())
        .for_each(|v| w.put(&v.to_le_bytes()));
    w.put(&[s.owner]);
    w.put(&s.class.to_le_bytes());
    w.put(&s.z.to_bits().to_le_bytes());
    // The projectile's own id and class (version 184, `crate::remains`).
    w.put(&shot.id.to_le_bytes());
    w.put(&shot.projectile.to_le_bytes());
    // Its attack goals that count toward its owner's war (version 193, `crate::war`).
    w.put(&[shot.war]);
    // Its place on the world's list (version 206, `crate::unit_list`).
    w.put(&shot.list_place.to_le_bytes());
    // A missile's flight (version 149): a flag, then its words
    // (`crate::missiles::Missile::words`; its SelectNewTarget flag since version 176).
    w.put(&[u8::from(shot.missile.is_some())]);
    if let Some(m) = shot.missile {
        m.words().iter().for_each(|word| w.put(&word.to_le_bytes()));
    }
    // A ballistic projectile's flight (version 104): a flag, then its words.
    w.put(&[u8::from(shot.ballistic.is_some())]);
    if let Some(b) = shot.ballistic {
        b.words().iter().for_each(|word| w.put(&word.to_le_bytes()));
    }
    // What its record in the original's format keeps (version 288, `crate::shots::Kept`).
    let kept = shot.kept;
    let (tile_x, tile_y) = (kept.goal_tile.0.to_le_bytes(), kept.goal_tile.1.to_le_bytes());
    w.put(&kept.bob_phase.to_bits().to_le_bytes());
    w.put(&tile_x);
    w.put(&tile_y);
    kept.ground.iter().for_each(|v| w.put(&v.to_bits().to_le_bytes()));
    w.put(&kept.kills.to_le_bytes());
    w.put(&kept.speed.to_bits().to_le_bytes());
    // Where its launcher stood when it was rebuilt (version 316, `crate::shots::Source`).
    let rebuilt_at = s.rebuilt_at.unwrap_or(NOT_REBUILT);
    w.put(&rebuilt_at.0.to_le_bytes());
    w.put(&rebuilt_at.1.to_le_bytes());
    // The graphic it was made with (version 336, `crate::shots::Shot::made_graphic`).
    w.put(&shot.made_graphic.to_le_bytes());
    // Its launcher's high mode as it left the game (version 346).
    w.put(&[u8::from(s.gone_high)]);
    // Nine words, the owner, the class, z, the id, the projectile class, its war goals and
    // the three flags; then the flights' words, and the kept fields.
    let expected = 55
        + usize::from(shot.missile.is_some()) * 4 * crate::missiles::MISSILE_WORDS
        + usize::from(shot.ballistic.is_some()) * 4 * crate::ballistic::BALLISTIC_WORDS
        + KEPT_BYTES
        + REBUILT_BYTES
        + size_of::<i32>();
    assert_eq!(w.at - before, expected, "the shot at its width");
    expected
}

/// The bytes of a shot's [`crate::shots::Kept`]: the phase, the tile, the point, the kills and
/// the speed.
const KEPT_BYTES: usize = 4 + 8 + 12 + 2 + 4;

/// The bytes of a shot's [`crate::shots::Source::rebuilt_at`], and what stands for none, a tile
/// off any map.
const REBUILT_BYTES: usize = 4;
const NOT_REBUILT: (u16, u16) = (u16::MAX, u16::MAX);

/// The shots in flight, each with its missile's or ballistic projectile's flight.
fn shots(w: &mut Writer<'_>, world: &World<'_>) {
    assert!(world.shot_count <= crate::shots::SHOTS_MAX);
    let before = w.at;
    let mut expected = 4;
    w.put(&u32::try_from(world.shot_count).expect("bounded").to_le_bytes());
    for flying in &world.shots[..world.shot_count] {
        expected += shot(w, flying);
    }
    assert_eq!(w.at - before, expected, "every shot at its width");
    // The ground shots' remains (version 184, `crate::remains`), each with its transformation
    // and speed since version 232.
    let remains = world.remains();
    w.put(&u32::try_from(remains.len()).expect("bounded").to_le_bytes());
    expected += 4;
    for remains in remains {
        remains.words().iter().for_each(|v| w.put(&v.to_le_bytes()));
        // Its place on the world's list (version 206, `crate::unit_list`), and on the active
        // list (version 258, `crate::tick`).
        w.put(&remains.list_place.to_le_bytes());
        w.put(&remains.activation.to_le_bytes());
        expected += 4 * crate::remains::REMAINS_WORDS + 2 + 4;
        // The shot as it landed (version 288).
        expected += shot(w, &remains.landed);
    }
    assert_eq!(w.at - before, expected, "remains");
}

/// The shared model files' variants and the classes' media references
/// (`crate::media_references`).
fn put_media(world: &World<'_>, w: &mut Writer<'_>) {
    let variants = world.loaded_variants();
    variants.iter().for_each(|v| w.put(&[*v]));
    world.media_references.iter().for_each(|word| w.put(&word.to_le_bytes()));
    assert_eq!(variants.len(), crate::models::SHARED_MAX, "a fixed record");
    assert!(world.media_references.len() == crate::media_references::REFERENCE_WORDS);
}

/// Writes `world` into `out`; returns the bytes written.
pub fn save(world: &World<'_>, out: &mut [u8]) -> Result<u32, SaveError> {
    let mut w = Writer { out, at: 0 };
    w.put(&MAGIC);
    w.put(&(VERSION).to_le_bytes());
    shape(world).into_iter().for_each(|value| w.put(&(value).to_le_bytes()));
    let (tick, random, searches) = world.save_counters();
    w.put(&(tick).to_le_bytes());
    w.put(&(random).to_le_bytes());
    w.put(&(searches).to_le_bytes());
    let (step, clock) = (world.time_step(), world.game_clock());
    w.put(&(step.rate).to_le_bytes());
    w.put(&(step.speed).to_le_bytes());
    w.put(&(clock.milliseconds()).to_le_bytes());
    w.put(&(world.area_beat()).to_le_bytes());
    w.put(&[u8::from(world.cinematic)]);
    put_media(world, &mut w);
    for player in 0..PLAYER_COUNT_MAX {
        world.save_player(u8::try_from(player).expect("small"), &mut |p| {
            covered::player(p);
            w.put(&[u8::from(p.present)]);
            w.put(&[p.flags()]);
            p.stockpile.iter().for_each(|s| w.put(&(*s).to_le_bytes()));
            p.researched.iter().for_each(|r| w.put(&(*r).to_le_bytes()));
            w.put(&(p.enemies).to_le_bytes());
            w.put(&[p.epoch]);
            p.epoch_progress.iter().for_each(|e| w.put(&[*e]));
            let rows = p.statistics.last.iter().chain(&p.statistics.highest);
            rows.chain(&p.statistics.increases).for_each(|v| w.put(&v.to_le_bytes()));
            w.put(&[p.statistics.epoch_samples]);
            for sample in p.statistics.epoch_history() {
                w.put(&sample.value.to_le_bytes());
                w.put(&sample.milliseconds.to_le_bytes());
            }
            p.tributes.iter().flatten().for_each(|t| w.put(&(*t).to_le_bytes()));
            w.put(&(p.out_milliseconds).to_le_bytes());
            w.put(&(p.interface_graphic).to_le_bytes());
        });
        w.put(&(world.serials[player]).to_le_bytes());
    }
    let pending = world.pending_commands();
    w.put(&(u32::try_from(pending.len()).expect("bounded")).to_le_bytes());
    pending.iter().for_each(|c| command(&mut w, c));
    for (stats, base) in world.stats.iter().zip(world.rules.classes.iter().cycle()) {
        stat(&mut w, stats, base);
    }
    patrols(&mut w, world);
    explorations(&mut w, world);
    queue_tails(&mut w, world);
    // The active list: the last stamp given and the last that joined; each unit and shot
    // carries its own (`crate::active`).
    w.put(&world.activations.to_le_bytes());
    w.put(&world.joined.to_le_bytes());
    units(&mut w, world);
    // Each player's unit list in its order (version 155, `crate::owner_lists`).
    world.owner_list_order(&mut |word| w.put(&word.to_le_bytes()));
    // The world's list of complex units in its order (version 195, `crate::unit_list`), each
    // with its key, and a projectile's place with its tile y too (version 206).
    w.put(&world.unit_list.len().to_le_bytes());
    world.unit_list.order(&mut |slot| {
        w.put(&crate::unit_list::saved_word(slot).to_le_bytes());
        w.put(&world.unit_list.key(slot).to_le_bytes());
        if crate::unit_list::UnitList::is_projectile(slot) {
            w.put(&world.unit_list.projectile_tile(slot).1.to_le_bytes());
        }
    });
    // The free projectile places in the order they are taken from (version 206).
    let free = world.unit_list.free_places();
    w.put(&u32::try_from(free.len()).expect("a few places").to_le_bytes());
    free.iter().for_each(|place| w.put(&place.to_le_bytes()));
    // The towns' patrol points' places among them (version 319).
    for point in world.town_points() {
        w.put(&point.list_place.to_le_bytes());
    }
    world.map.counters().iter().for_each(|c| w.put(&(*c).to_le_bytes()));
    world.map.heights().iter().for_each(|h| w.put(&h.to_bits().to_le_bytes()));
    stale_lowest(&mut w, world);
    shots(&mut w, world);
    calamities(&mut w, world);
    w.put(&[u8::from(world.conquest), u8::from(world.over), world.wonders_needed]);
    // The world's game flags and town counter (version 141, `crate::world_options`).
    w.put(&world.options.bytes());
    // Whether the game came from a scenario's file (version 224, `crate::scenario_game`).
    w.put(&[u8::from(world.scenario_game)]);
    w.put(&[u8::from(world.cinematic_end_due)]);
    w.put(&world.gather_factor.to_bits().to_le_bytes());
    variant_and_trees(&mut w, world);
    computer_players(&mut w, world);
    // The unit managers' records (version 191, `crate::computer::records`).
    world.records.visit(&mut |word| w.put(&word.to_le_bytes()));
    w.put(&world.population_limit.to_le_bytes());
    // The game options' starting and ending epochs, when given (version 250).
    let (given, (start, end)) = (world.game_epochs.is_some(), world.game_epochs.unwrap_or((0, 0)));
    w.put(&[u8::from(given), start, end]);
    world.population_bonus.iter().for_each(|b| w.put(&b.to_le_bytes()));
    // The techs' share apart (version 206, `EEPlayer+0xb20`).
    world.population_tech_bonus.iter().for_each(|b| w.put(&b.to_le_bytes()));
    // The techs a loaded game shut come last (version 221, `crate::restore_production`).
    let bits = world.disabled.iter().chain(&world.obsolete).chain(&world.opened);
    let words = bits.chain(&world.shut).flatten();
    words.for_each(|word| w.put(&word.to_le_bytes()));
    world.editor_techs.iter().for_each(|e| w.put(&[u8::from(*e)]));
    let factors = world.conversion_susceptibility.iter().chain(&world.elevation_bonus);
    factors.for_each(|f| w.put(&f.to_bits().to_le_bytes()));
    // The war states and attack goal counts (version 148).
    let wars = world.wars.iter().flat_map(|war| war.words());
    wars.for_each(|word| w.put(&word.to_le_bytes()));
    // The damage each player's units took by attacking player (version 179).
    let tallies = world.wars.iter().flat_map(|war| war.damage_by);
    tallies.for_each(|tally| w.put(&tally.to_le_bytes()));
    world.ai_toggles.chunks(8).for_each(|part| w.put(part));
    world.population_target.iter().for_each(|t| w.put(&t.unwrap_or(u32::MAX).to_le_bytes()));
    paths(&mut w, world);
    long_paths(&mut w, world);
    flights(&mut w, world);
    awaited(&mut w, world);
    area_sources(&mut w, world);
    contact_heights(&mut w, world);
    older_marks(&mut w, world);
    standing_points(&mut w, world);
    contact_points(&mut w, world);
    copied_units(&mut w, world);
    world.keepers().iter().for_each(|count| w.put(&count.to_le_bytes()));
    farm_sways(&mut w, world);
    builders_kept(&mut w, world);
    farm_grounds(&mut w, world);
    dead_awaited(&mut w, world);
    air_places(&mut w, world);
    last_sections(&mut w, world);
    ending(&mut w, world);
    let length = u32::try_from(w.at).map_err(|_| SaveError::Small { needed: u32::MAX })?;
    if w.at > w.out.len() {
        return Err(SaveError::Small { needed: length });
    }
    assert!(length > 8);
    assert_eq!(&w.out[..4], &MAGIC);
    Ok(length)
}

/// What a save ends with only when there is any: the air traffic totals (version 314), and the
/// old bodies still named (version 317), how many and then each one's words, and the units of the
/// saved groups the game's file held (version 340), each one's player, group and id, and the
/// projectiles' stamps (version 344, [`stamps`]), and what each player's population has apart from
/// its living units' (version 347, `World::recount_population`). What stands
/// before one that is written is written too, so that a reader knows where each starts.
fn ending(w: &mut Writer<'_>, world: &World<'_>) {
    let before = w.at;
    world.air_loaded.words().for_each(|word| w.put(&word.to_le_bytes()));
    let (bodies, groups) = (world.gone_bodies.all(), world.loaded_groups());
    let apart = world.population_apart.iter().any(|apart| *apart != 0);
    let stamped = has_stamps(world) || apart;
    if bodies.is_empty() && groups.is_empty() && !stamped {
        return;
    }
    if w.at == before {
        (0..crate::traffic_load::LOADED_WORDS).for_each(|_| w.put(&0u32.to_le_bytes()));
    }
    assert_eq!(w.at - before, 4 * crate::traffic_load::LOADED_WORDS, "the totals");
    w.put(&u32::try_from(bodies.len()).expect("a bounded table").to_le_bytes());
    for body in bodies {
        body.words().iter().for_each(|word| w.put(&word.to_le_bytes()));
    }
    if !groups.is_empty() || stamped {
        w.put(&u16::try_from(groups.len()).expect("a bounded list").to_le_bytes());
    }
    for entry in groups {
        w.put(&[entry.player, entry.group]);
        w.put(&entry.unit.to_le_bytes());
    }
    if stamped {
        stamps(w, world);
    }
    if apart {
        world.population_apart.iter().for_each(|apart| w.put(&apart.to_le_bytes()));
    }
    assert!(w.at > before, "something written");
}

/// Whether [`stamps`] has anything to say.
fn has_stamps(world: &World<'_>) -> bool {
    let flying = world.shot_count > 0 || !world.remains().is_empty();
    assert!(world.shot_count <= crate::shots::SHOTS_MAX, "a bounded sky");
    flying || world.units().iter().any(|unit| unit.blocker_tile.is_some())
}

/// How many projectiles there are, in flight then lying, and when each came onto its tile
/// (`crate::unit_list::UnitList::stamp`), and where the projectiles that units' waypoints were
/// given up to were deleted (`Unit::blocker_tile`): how many, then each one's slot and tile.
fn stamps(w: &mut Writer<'_>, world: &World<'_>) {
    let before = w.at;
    let projectiles = world.shot_count + world.remains().len();
    w.put(&u32::try_from(projectiles).expect("a bounded sky").to_le_bytes());
    let shots = world.shots().iter().map(|shot| shot.list_place);
    let places = shots.chain(world.remains().iter().map(|left| left.list_place));
    places.for_each(|place| w.put(&world.unit_list.stamp(place).to_le_bytes()));
    let kept = || (0u32..).zip(world.units()).filter_map(|(at, u)| Some((at, u.blocker_tile?)));
    let count = kept().count();
    w.put(&u32::try_from(count).expect("bounded by the units").to_le_bytes());
    for (slot, (x, y)) in kept() {
        w.put(&slot.to_le_bytes());
        w.put(&x.to_le_bytes());
        w.put(&y.to_le_bytes());
    }
    assert!(count <= world.units().len(), "one a unit");
    assert_eq!(w.at - before, 4 * projectiles + 8 + 8 * count, "every stamp and tile");
}

/// What each player's population has apart from its living units', which ends a save when there is
/// any (version 347, [`ending`]).
fn read_population_apart(
    world: &mut World<'_>,
    r: &mut Reader<'_>,
    (write, version): (bool, u32),
) -> Result<(), LoadError> {
    let mut apart = [0i32; PLAYER_COUNT_MAX];
    if version >= 347 && r.at < r.bytes.len() {
        for apart in &mut apart {
            *apart = r.i32()?;
        }
    }
    // No more than all the units a table holds at 1000 each, the most a class takes.
    if apart.iter().any(|a| a.unsigned_abs() > crate::units::UNIT_COUNT_MAX * 1000) {
        return Err(LoadError::Malformed);
    }
    if write {
        world.population_apart = apart;
    }
    assert!(r.at <= r.bytes.len(), "read inside the save");
    assert!(version >= 347 || apart == [0; PLAYER_COUNT_MAX], "an older save has none");
    Ok(())
}

/// What [`stamps`] wrote. A save that ends without it, or an older one, has no projectile or
/// tells nothing of its place: it is then the newest on its tile, as those builds took it.
fn read_stamps(
    world: &mut World<'_>,
    r: &mut Reader<'_>,
    (write, version): (bool, u32),
) -> Result<(), LoadError> {
    if version < STAMPS_VERSION || r.at >= r.bytes.len() {
        return Ok(());
    }
    let projectiles = crate::map::index(r.u32()?);
    if write && projectiles != world.shot_count + world.remains().len() {
        return Err(LoadError::Malformed);
    }
    for at in 0..projectiles {
        let stamp = r.u32()?;
        if stamp == 0 {
            return Err(LoadError::Malformed);
        }
        if write {
            world.set_projectile_stamp(at, stamp);
        }
    }
    let side = world.map.side();
    for _ in 0..r.u32()? {
        let (slot, x, y) = (r.u32()?, r.u16()?, r.u16()?);
        if u32::from(x) >= side || u32::from(y) >= side {
            return Err(LoadError::Malformed);
        }
        if write {
            if slot >= world.unit_count {
                return Err(LoadError::Malformed);
            }
            world.unit_mut(slot).blocker_tile = Some((x, y));
        }
    }
    assert!(version >= STAMPS_VERSION, "a save that has them");
    assert!(r.at <= r.bytes.len(), "read inside the save");
    Ok(())
}

/// The saved groups' units [`ending`] wrote; none in a save that ends without them, or an older
/// one.
fn read_loaded_groups(
    world: &mut World<'_>,
    r: &mut Reader<'_>,
    (write, version): (bool, u32),
) -> Result<(), LoadError> {
    let mut loaded = crate::saved_selections::LoadedGroups::EMPTY;
    if version >= LOADED_GROUPS_VERSION && r.at < r.bytes.len() {
        for _ in 0..u16::from_le_bytes(r.take()?) {
            let [player, group] = r.take::<2>()?;
            let entry = crate::saved_selections::Loaded { player, group, unit: r.u32()? };
            loaded.push(entry).map_err(|_| LoadError::Malformed)?;
        }
    }
    if write {
        world.moves.loaded_groups = loaded;
    }
    assert!(r.at <= r.bytes.len(), "read inside the save");
    Ok(())
}

/// The bodies [`ending`] wrote; none in a save that ends without them, or an older one.
fn read_bodies(
    world: &mut World<'_>,
    r: &mut Reader<'_>,
    (write, version): (bool, u32),
) -> Result<(), LoadError> {
    let mut bodies = crate::gone_bodies::GoneBodies::EMPTY;
    if version >= 317 && r.at < r.bytes.len() {
        let classes = world.rules.classes.len();
        let count = crate::map::index(r.u32()?);
        if count > crate::gone_bodies::BODIES_MAX {
            return Err(LoadError::Malformed);
        }
        for _ in 0..count {
            let words = [r.u32()?, r.u32()?, r.u32()?, r.u32()?];
            let body = crate::gone_bodies::Body::from_words(words, classes);
            if !body.is_some_and(|body| bodies.push(body)) {
                return Err(LoadError::Malformed);
            }
        }
    }
    if write {
        *world.gone_bodies = bodies;
    }
    assert!(r.at <= r.bytes.len(), "read inside the save");
    assert!(version >= 317 || bodies.all().is_empty(), "none before");
    Ok(())
}

/// The sections that end the save: the wonder powers, the attack events (version 152), the
/// teams, the repair sites, the build queues' spill (version 134), the trigger marks, the herds
/// and the environment manager (version 113), in that order.
fn last_sections(w: &mut Writer<'_>, world: &World<'_>) {
    let before = w.at;
    // Each player's wonder powers (version 89; the counts of powers 3 to 5, version 97).
    for powers in &world.wonder_powers {
        let bytes = powers.bytes();
        w.put(&bytes[..1]);
        w.put(&bytes[1..5]);
        w.put(&bytes[5..9]);
        w.put(&bytes[9..]);
    }
    let powers: usize = world.wonder_powers.iter().map(|p| p.bytes().len()).sum();
    assert_eq!(w.at - before, powers, "every power's bytes, split as fields");
    // Each player's events (version 152; every kind, version 163; a two-byte count, version
    // 251): the count, then each event.
    for events in world.events.iter() {
        let listed = w.at;
        w.put(&u16::try_from(events.len()).expect("a bounded list").to_le_bytes());
        let mut width = 2;
        for event in events.all() {
            let bytes = event.bytes();
            bytes[..20].chunks_exact(4).for_each(|word| w.put(word));
            w.put(&bytes[20..21]);
            bytes[21..].chunks_exact(4).for_each(|word| w.put(word));
            width += bytes.len();
        }
        assert_eq!(w.at - listed, width, "the count, then every event's bytes");
    }
    world.teams.words(&mut |word| w.put(&word.to_le_bytes()));
    repair_sites(w, world);
    build_spill(w, world);
    trigger_marks(w, world);
    herds(w, world);
    world.environment().words().iter().for_each(|word| w.put(&word.to_le_bytes()));
    // The players in use (version 128).
    w.put(&[world.players_in_use]);
    // The file's computer kinds (version 138).
    w.put(&world.computer_kinds.to_le_bytes());
    // The seats a person took from the file's computer players (version 219).
    w.put(&world.replaced.to_le_bytes());
    // What Set AI Variable effects left on the computer players, and the groups scenario
    // effects posted (version 132).
    world.ai_variables.visit(&mut |word| w.put(&word.to_le_bytes()));
    world.scenario_orders.visit(&mut |word| w.put(&word.to_le_bytes()));
    // The combat managers' task lists (version 138), and the computer players' wonder notices
    // and flags (version 141).
    // The world has no tasks, so the word of its count is the serial the rectangle areas follow.
    assert!(world.tasks.of(0).is_empty(), "the world has no tasks");
    w.put(&world.rectangle_base.to_le_bytes());
    for (player, _) in (0u8..).zip(&world.players).skip(1) {
        world.tasks.visit(player, &mut |word| w.put(&word.to_le_bytes()));
    }
    world.combat.wonders.visit(&mut |word| w.put(&word.to_le_bytes()));
    // The combat managers' hit buckets and answers not yet run (version 155).
    world.combat.hits.visit(&mut |word| w.put(&word.to_le_bytes()));
    // The formation objects and their holders (version 160).
    formation_objects(w, &world.moves.formations);
    // The moves' groups that last after the order (version 137).
    active_groups(w, world);
    // Every player's towns (version 183, `crate::town_list`).
    world.town_lists.words(&mut |word| w.put(&word.to_le_bytes()));
    // The civilization timer's flags (version 198, `EEPhysics+0xe3..+0xe5`).
    w.put(&[world.civilization_timer.flags()]);
    // The players' civilization codes and bought flags (version 215).
    let (bought, codes) = world.civilizations.saved();
    w.put(&bought.to_le_bytes());
    for list in codes {
        w.put(&[u8::try_from(list.len()).expect("a bounded list")]);
        list.iter().for_each(|code| w.put(&code.to_le_bytes()));
    }
    player_records(w, world);
    fog_images(w, world);
    assert!(w.at > before, "the trigger marks at least");
}

/// The byte before a production queue whose length does not fit below it: the length follows as
/// two bytes, since version 307. An older save's queue held at most this many.
const LONG_QUEUE: u8 = u8::MAX;
/// The first version with production queues longer than a byte counts.
const LONG_QUEUE_VERSION: u32 = 307;
/// The first version with goal queues longer than a byte counts ([`goal_queue`]).
const LONG_GOALS_VERSION: u32 = 332;
/// The first version with the players' fog images of the buildings.
const FOG_VERSION: u32 = 306;

/// Who saw each building at the last tick's end and who holds an image of it (version 306,
/// `crate::fog_images`): how many units have either, then each one's slot and two masks.
fn fog_images(w: &mut Writer<'_>, world: &World<'_>) {
    let before = w.at;
    let none = crate::fog_images::Fog::default();
    let fogged = || (0u32..).zip(world.units()).filter(|(_, unit)| unit.fog != none);
    let count = fogged().count();
    w.put(&u32::try_from(count).expect("bounded by the units").to_le_bytes());
    for (slot, unit) in fogged() {
        w.put(&slot.to_le_bytes());
        w.put(&unit.fog.seen.to_le_bytes());
        w.put(&unit.fog.images.to_le_bytes());
    }
    assert!(count <= world.units().len(), "one a unit");
    assert_eq!(w.at - before, 4 + 12 * count, "the entries");
}

/// What [`fog_images`] wrote; an older save's are told from its explored ground.
fn read_fog_images(
    world: &mut World<'_>,
    r: &mut Reader<'_>,
    (write, version): (bool, u32),
) -> Result<(), LoadError> {
    if version < FOG_VERSION {
        if write {
            world.assume_fog_images();
        }
        return Ok(());
    }
    let count = r.u32()?;
    for _ in 0..count {
        let (slot, seen, images) = (r.u32()?, r.u32()?, r.u32()?);
        if (seen | images) >> PLAYER_COUNT_MAX != 0 || seen & images != 0 {
            return Err(LoadError::Malformed);
        }
        if write {
            if slot >= world.unit_count {
                return Err(LoadError::Malformed);
            }
            world.unit_mut(slot).fog = crate::fog_images::Fog { seen, images };
        }
    }
    assert!(version >= FOG_VERSION, "a save that has them");
    assert!(r.at <= r.bytes.len(), "read inside the save");
    Ok(())
}

/// What triggers mark on players (whole-map sight, civilization points, variables; the tribute
/// records are the players' own, `crate::player_records`), the time of day (the sun and its cycle), then the
/// combat handicap's level and a word that is always 0 (who is human, which the computer
/// players' own records say).
fn trigger_marks(w: &mut Writer<'_>, world: &World<'_>) {
    let before = w.at;
    w.put(&world.sees_all.to_le_bytes());
    w.put(&world.sight_off.to_le_bytes());
    world.civilization_points.iter().for_each(|p| w.put(&p.to_le_bytes()));
    world.variables.iter().flatten().for_each(|v| w.put(&v.to_le_bytes()));
    w.put(&world.sun.to_bits().to_le_bytes());
    w.put(&[u8::from(world.day_cycle)]);
    w.put(&[world.handicap_level]);
    w.put(&0u32.to_le_bytes());
    // The triggers' chat buffer (version 115).
    put_line(w, &world.chat);
    assert!(world.handicap_level <= 2, "a level the setter allows");
    let words = 1 + crate::world::VARIABLE_COUNT;
    let line = 1 + world.chat.bytes().len();
    assert_eq!(w.at - before, 8 + 4 * PLAYER_COUNT_MAX * words + 5 + 5 + line);
}

/// A chat line: its length in a byte, then its bytes.
fn put_line(w: &mut Writer<'_>, line: &crate::chat::Line) {
    let before = w.at;
    let bytes = line.bytes();
    w.put(&[u8::try_from(bytes.len()).expect("a line's length fits a byte")]);
    // A byte at a time: a line is up to 64 bytes and a field at most eight.
    bytes.iter().for_each(|byte| w.put(&[*byte]));
    assert!(bytes.len() <= crate::chat::LINE_BYTES_MAX);
    assert_eq!(w.at - before, 1 + bytes.len(), "the length, then the bytes");
}

/// `length` bytes of a chat line.
fn read_line_bytes(r: &mut Reader<'_>, length: u32) -> Result<crate::chat::Line, LoadError> {
    let length = crate::map::index(length);
    if length > crate::chat::LINE_BYTES_MAX {
        return Err(LoadError::Malformed);
    }
    let before = r.at;
    let mut bytes = [0u8; crate::chat::LINE_BYTES_MAX];
    for byte in &mut bytes[..length] {
        *byte = u8::from_le_bytes(r.take()?);
    }
    let line = crate::chat::Line::new(&bytes[..length]).ok_or(LoadError::Malformed)?;
    assert_eq!(line.bytes().len(), length, "every byte read");
    assert_eq!(r.at - before, length, "a byte a byte");
    Ok(line)
}

/// What the computer players keep in the world: their intelligence files, their groups and
/// their aid packages, their research, centers and walls, then their own state (timers,
/// requests, flags, the scheduler; `computer::State`), the hit mailboxes and the lent cost
/// reductions, each as words.
fn computer_players(w: &mut Writer<'_>, world: &World<'_>) {
    let before = w.at;
    let files = world.intelligence.iter().flatten();
    files.flat_map(|f| f.words()).for_each(|word| w.put(&word.to_le_bytes()));
    // The armies each file counts (version 248).
    let mut army_words = 0usize;
    for (observer, row) in (0u8..).zip(&world.intelligence) {
        for (observed, file) in (0u8..).zip(row) {
            for army in world.standing.of((observer, observed), file.armies) {
                army.words().iter().for_each(|word| w.put(&word.to_le_bytes()));
                army_words += crate::computer::standing::STOOD_WORDS;
            }
        }
    }
    // A free group slot is one word, 0 (version 221); a group in use is as long as what it holds
    // (version 271).
    let mut group_words = 0usize;
    for (player, slot) in crate::computer::groups::store::Groups::slots() {
        let live = world.groups.group(player, slot).mission.is_some();
        for word in world.groups.words(player, slot).take(if live { usize::MAX } else { 1 }) {
            w.put(&word.to_le_bytes());
            group_words += 1;
        }
    }
    // The packages, each with its enemy from bit 24 of its first word (version 219).
    let packages = world.aid.iter().flat_map(crate::computer::aid::words);
    let package_words = packages.map(|word| w.put(&word.to_le_bytes())).count();
    let research = world.research.iter().flat_map(|r| r.words());
    research.for_each(|word| w.put(&word.to_le_bytes()));
    world.centers.iter().for_each(|c| c.visit(&mut |word| w.put(&word.to_le_bytes())));
    let walls = world.walls.iter().flat_map(|c| c.words().into_iter().chain(c.further()));
    walls.for_each(|word| w.put(&word.to_le_bytes()));
    let further = world.walls.iter().map(|c| c.further().count()).sum::<usize>();
    for lists in world.gatherers.iter() {
        lists.visit(&mut |word| w.put(&word.to_le_bytes()));
    }
    world.computer_state.visit(&mut |word| w.put(&word.to_le_bytes()));
    let lent = world.computer_state.lent_words();
    lent.iter().for_each(|word| w.put(&word.to_le_bytes()));
    let drawn = crate::computer::new_epoch::drawn_words(&world.computer_state.drawn);
    drawn.iter().for_each(|word| w.put(&word.to_le_bytes()));
    let constructed = crate::create_game::constructed_words(&world.computer_state.constructed);
    constructed.iter().for_each(|word| w.put(&word.to_le_bytes()));
    // The personnel pools (version 202).
    let pools = &world.personnel;
    let further = further + pools.iter().map(|p| p.further().count()).sum::<usize>();
    let pools = pools.iter().flat_map(|p| p.words().into_iter().chain(p.further()));
    pools.for_each(|word| w.put(&word.to_le_bytes()));
    // The units no group took, each player's count and then its ids (version 286,
    // `Pool::pending`).
    let pending = world.personnel.iter().map(|p| p.pending());
    let further = further + pending.clone().map(<[u32]>::len).sum::<usize>();
    for ids in pending {
        w.put(&u32::try_from(ids.len()).expect("a bounded set").to_le_bytes());
        ids.iter().for_each(|id| w.put(&id.to_le_bytes()));
    }
    // An original saved game's computer records, held until the first step (version 248).
    let loaded = &world.computer_state.loaded;
    crate::computer::loaded::visit_loaded(loaded, &mut |word| w.put(&word.to_le_bytes()));
    let words = world.computer_state.word_count()
        + crate::computer::LENT_WORDS
        + crate::computer::new_epoch::DRAWN_WORDS
        + crate::create_game::CONSTRUCTED_WORDS
        + crate::computer::loaded::loaded_word_count(loaded)
        + PLAYER_COUNT_MAX
        + PLAYER_COUNT_MAX
            * (PLAYER_COUNT_MAX * crate::computer::intelligence::FILE_WORDS
                + crate::computer::personnel::POOL_WORDS
                + crate::computer::research::RESEARCH_WORDS
                + crate::computer::walls::WALL_WORDS);
    let words = words
        + army_words
        + group_words
        + world.centers.iter().map(|c| c.word_count()).sum::<usize>()
        + further
        + package_words
        + world.gatherers.iter().map(|g| g.word_count()).sum::<usize>();
    assert_eq!(w.at - before, 4 * words, "every word of every table");
    assert!(w.at > before, "something written");
}

/// An airport's order as a save tag and three words: a command's number from 0 to 16 in its tag
/// (a larger one, which does nothing, as 16), clearing the commands, and Scramble.
fn airport_words(action: &Action) -> (u8, u32, u32, u32) {
    let words = match *action {
        Action::AirportCommand { airport, command, tile, target, append } => (
            AIRPORT_COMMAND_TAG + command.min(AIRPORT_COMMAND_MAX),
            airport,
            u32::from(append) << 31 | u32::from(tile.0 & 0x7fff) << 16 | u32::from(tile.1),
            target.unwrap_or(u32::MAX),
        ),
        Action::ClearAirport { airport } => (CLEAR_AIRPORT_TAG, airport, 0, 0),
        Action::IncrementRallyTimer { airport, queue } => {
            (RALLY_TIMER_TAG, airport, u32::from(queue), 0)
        }
        Action::Scramble { unit, tile } => {
            (SCRAMBLE_TAG, unit, u32::from(tile.0) << 16 | u32::from(tile.1), 0)
        }
        _ => unreachable!("only the airport's orders come here"),
    };
    let tagged = (AIRPORT_COMMAND_TAG..=SCRAMBLE_TAG).contains(&words.0);
    assert!(tagged || words.0 == RALLY_TIMER_TAG, "an airport tag");
    assert!(words.0 != CLEAR_AIRPORT_TAG || words.2 == 0, "clearing names only the airport");
    words
}

/// Return to base and smart farmers (the first member's tag after the others') as a save tag
/// and three words.
fn flagged_words(action: &Action) -> (u8, u32, u32, u32) {
    let words = match *action {
        Action::ReturnToBase { unit, airport } => (RETURN_TO_BASE_TAG, unit, airport, 0),
        Action::SmartFarmers { unit, granary, first } => {
            (SMART_FARMERS_TAG + u8::from(first), unit, granary, 0)
        }
        _ => unreachable!("only return to base and smart farmers"),
    };
    assert!((RETURN_TO_BASE_TAG..TAG_END).contains(&words.0), "their tags");
    assert_eq!(words.3, 0, "two words");
    words
}

/// A shift-queued order as a save tag and three words: [`QUEUE_TAG`] plus its kind, then the
/// words of its plain order.
fn queued_words(unit: u32, order: crate::command::Queued) -> (u8, u32, u32, u32) {
    use crate::command::Queued;
    let pack = |(x, y): (u16, u16)| u32::from(x) << 16 | u32::from(y);
    let words = match order {
        Queued::Move { goal } => (QUEUE_TAG, unit, u32::from(goal.0), u32::from(goal.1)),
        Queued::Attack { target } => (QUEUE_TAG + 1, unit, target, 0),
        Queued::AttackGround { tile } => (QUEUE_TAG + 2, unit, pack(tile), 0),
        Queued::Gather { target } => (QUEUE_TAG + 3, unit, target, 0),
        Queued::Construct { target } => (QUEUE_TAG + 4, unit, target, 0),
        Queued::Build { class, tile } => (QUEUE_TAG + 5, unit, u32::from(class), pack(tile)),
        Queued::ReturnToBase { airport } => (QUEUE_TAG + 6, unit, airport, 0),
        Queued::Rally { tile, target } => (QUEUE_TAG + 7, unit, pack(tile), target.wrapping_add(1)),
    };
    assert!((QUEUE_TAG..QUEUE_TAG + QUEUE_KINDS).contains(&words.0), "a queued order's tag");
    assert_eq!(words.1, unit, "the unit first");
    words
}

/// A shift-queued order read back from its tag and words ([`queued_words`]).
fn read_queued_order(tag: u8, (a, b, c): (u32, u32, u32)) -> Result<Action, LoadError> {
    use crate::command::Queued;
    let half = |v: u32| u16::try_from(v).map_err(|_| LoadError::Malformed);
    let order = match tag - QUEUE_TAG {
        0 => Queued::Move { goal: (half(b)?, half(c)?) },
        1 => Queued::Attack { target: b },
        2 => Queued::AttackGround { tile: (half(b >> 16)?, half(b & 0xffff)?) },
        3 => Queued::Gather { target: b },
        4 => Queued::Construct { target: b },
        5 => Queued::Build {
            class: u16::try_from(b).map_err(|_| LoadError::Malformed)?,
            tile: (half(c >> 16)?, half(c & 0xffff)?),
        },
        6 => Queued::ReturnToBase { airport: b },
        7 => Queued::Rally { tile: (half(b >> 16)?, half(b & 0xffff)?), target: c.wrapping_sub(1) },
        _ => return Err(LoadError::Malformed),
    };
    assert!(tag >= QUEUE_TAG, "a queued order's tag");
    assert!(tag < QUEUE_TAG + QUEUE_KINDS, "a known kind");
    Ok(Action::Queue { unit: a, order })
}

/// The words of the commands added last: a stockpile change, a gate, a chat line, a report, a
/// drop-off, a group move's unit, a formation's change and an order's member.
fn newest_words(action: &Action) -> (u8, u32, u32, u32) {
    let words = match *action {
        Action::AddRemoveResources { player, resource, amount, add } => (
            ADD_REMOVE_TAG,
            u32::from(player) << 16 | u32::from(resource) << 8 | u32::from(add),
            amount,
            0,
        ),
        Action::BuildGate { tech, tile, orientation } => (
            BUILD_GATE_TAG,
            u32::from_ne_bytes(tech.to_ne_bytes()),
            u32::from(tile.0) << 16 | u32::from(tile.1),
            u32::from(orientation),
        ),
        Action::Chat { line } => {
            (CHAT_TAG, u32::try_from(line.bytes().len()).expect("a short line"), 0, 0)
        }
        Action::ReportStatistics { clicks, selections } => {
            (REPORT_STATISTICS_TAG, clicks, selections, 0)
        }
        Action::DropOff { unit, building } => (DROP_OFF_TAG, unit, building, 0),
        Action::GroupMove { unit, x, y, .. } => (GROUP_MOVE_TAG, unit, x, y),
        Action::GroupFormation { message, value } => {
            (GROUP_FORMATION_TAG, u32::from(message), u32::from(value), 0)
        }
        Action::Member { unit, a, b, .. } => (MEMBER_TAG, unit, a, b),
        _ => unreachable!("only the newest commands come here"),
    };
    assert!(words.0 < TAG_END, "a known command tag");
    assert!(words.0 >= BUILD_GATE_TAG, "one of the newest");
    words
}

/// A command's tick, player and sequence, which every command starts with.
fn command_head(w: &mut Writer<'_>, command: &Command) {
    let before = w.at;
    w.put(&(command.tick).to_le_bytes());
    w.put(&[command.player]);
    w.put(&(command.sequence).to_le_bytes());
    assert_eq!(w.at - before, 9, "a tick, a player and a sequence");
}

fn command(w: &mut Writer<'_>, command: &Command) {
    command_head(w, command);
    let (tag, a, b, c) = match command.action {
        Action::Resign => (0u8, 0u32, 0u32, 0u32),
        Action::Move { unit, goal } => (1, unit, u32::from(goal.0), u32::from(goal.1)),
        Action::Attack { unit, target } => (2, unit, target, 0),
        Action::Train { building, class } => (3, building, u32::from(class), 0),
        Action::Research { building, tech } => {
            (4, building, u32::from_ne_bytes(tech.to_ne_bytes()), 0)
        }
        Action::Build { unit, class, tile } => {
            (5, unit, u32::from(class), u32::from(tile.0) << 16 | u32::from(tile.1))
        }
        Action::Construct { unit, target } => (6, unit, target, 0),
        Action::Gather { unit, target } => (7, unit, target, 0),
        Action::SetStance { other, war } => (8, u32::from(other), u32::from(war), 0),
        Action::MoveAt { unit, goal, pace } => {
            (9, unit, u32::from(goal.0) << 16 | u32::from(goal.1), u32::from(pace))
        }
        Action::Tribute { to, resource, amount } => {
            (10, u32::from(to), u32::from(resource), amount)
        }
        Action::Cast { unit, tech, tile } => (
            11,
            unit,
            u32::from_ne_bytes(tech.to_ne_bytes()),
            u32::from(tile.0) << 16 | u32::from(tile.1),
        ),
        Action::CastOn { unit, tech, target, .. } => {
            (12, unit, u32::from_ne_bytes(tech.to_ne_bytes()), target)
        }
        Action::Stop { unit } => (13, unit, 0, 0),
        Action::SetBehavior { unit, stance } => (14, unit, u32::from(stance), 0),
        Action::Explore { unit } => (15, unit, 0, 0),
        Action::Delete { unit } => (17, unit, 0, 0),
        Action::Improve { unit, stat } => (19, unit, u32::from(stat), 0),
        Action::Unimprove { unit, stat } => (20, unit, u32::from(stat), 0),
        Action::Garrison { unit, container } => (21, unit, container, 0),
        Action::Patrol { unit, x, y } => (22, unit, u32::from(x), u32::from(y)),
        Action::Load { unit, transport } => (23, unit, transport, 0),
        Action::Unload { transport, x, y } => (24, transport, u32::from(x), u32::from(y)),
        // The target one above, so 0 is none.
        Action::SetRally { building, tile, target } => {
            (18, building, u32::from(tile.0) << 16 | u32::from(tile.1), target.wrapping_add(1))
        }
        Action::Dequeue { building, tech } => {
            (16, building, u32::from_ne_bytes(tech.to_ne_bytes()), 0)
        }
        Action::AttackGround { unit, tile } => {
            (27, unit, u32::from(tile.0) << 16 | u32::from(tile.1), 0)
        }
        Action::Select { unit } => (25, unit, 0, 0),
        Action::Unselect { unit } => (26, unit, 0, 0),
        Action::Lock { unit, locked } => (28, unit, u32::from(locked), 0),
        Action::Heal { unit, target } => (29, unit, target, 0),
        Action::Replant { granary } => (30, granary, 0, 0),
        Action::Disband { unit } => (31, unit, 0, 0),
        Action::SelfDestruct { unit } => (32, unit, 0, 0),
        Action::AirportCommand { .. }
        | Action::ClearAirport { .. }
        | Action::IncrementRallyTimer { .. }
        | Action::Scramble { .. } => airport_words(&command.action),
        Action::Queue { unit, order } => queued_words(unit, order),
        Action::ReturnToBase { .. } | Action::SmartFarmers { .. } => flagged_words(&command.action),
        Action::UnloadPassenger { transport, unit } => (UNLOAD_PASSENGER_TAG, transport, unit, 0),
        Action::CancelProduction { building } => (CANCEL_PRODUCTION_TAG, building, 0, 0),
        Action::Flare { tile } => (FLARE_TAG, u32::from(tile.0), u32::from(tile.1), 0),
        Action::AttackPlayers { defend } => (ATTACK_PLAYERS_TAG, u32::from(defend), 0, 0),
        Action::GameSpeed { speed } => (GAME_SPEED_TAG, speed, 0, 0),
        Action::SortSelection { order, target } => {
            (SORT_SELECTION_TAG, target, u32::from(order), 0)
        }
        Action::AddRemoveResources { .. }
        | Action::BuildGate { .. }
        | Action::Chat { .. }
        | Action::ReportStatistics { .. }
        | Action::DropOff { .. }
        | Action::GroupMove { .. }
        | Action::GroupFormation { .. }
        | Action::Member { .. } => newest_words(&command.action),
        Action::ShiftMode { on, clock } => (SHIFT_MODE_TAG, u32::from(on), clock, 0),
        Action::ClickPoint { x, y } => (CLICK_POINT_TAG, x, y, 0),
        Action::Gesture { message, value } => (GESTURE_TAG, u32::from(message), value, 0),
        Action::DeleteLeader => (DELETE_LEADER_TAG, 0, 0, 0),
        Action::Cheat { code, argument } => (CHEAT_TAG, code, argument, 0),
        Action::IncrementEpoch => (INCREMENT_EPOCH_TAG, 0, 0, 0),
        Action::ToggleWorldVisible => (WORLD_VISIBLE_TAG, 0, 0, 0),
        Action::Concede
        | Action::GameSaved
        | Action::CivilizationTimerExpired { .. }
        | Action::Produce { .. }
        | Action::Unproduce { .. }
        | Action::PlaceBuilding { .. }
        | Action::CivilizationPurchase { .. }
        | Action::CivilizationRequest { .. } => on_selection_words(command.action),
        Action::BuildWall { unit, start, end, .. } => {
            (BUILD_WALL_TAG, unit, packed(start), packed(end))
        }
    };
    w.put(&[tag]);
    [a, b, c].into_iter().for_each(|v| w.put(&(v).to_le_bytes()));
    command_tail(w, &command.action);
    assert!(tag < TAG_END, "a known command tag");
    assert!(usize::from(command.player) < PLAYER_COUNT_MAX);
}

/// A part of the civilization purchase (version 215) or request (216) from its tag, its three
/// words and its codes.
fn read_purchase(
    r: &mut Reader<'_>,
    tag: u8,
    (a, b, c): (u32, u32, u32),
) -> Result<Action, LoadError> {
    use crate::civilization_purchase::CODES_PER_PART;
    let mut codes = [0u16; CODES_PER_PART];
    for code in &mut codes {
        *code = u16::from_le_bytes(r.take()?);
    }
    let request = tag == CIVILIZATION_REQUEST_TAG;
    let player = u8::try_from(a).ok().filter(|p| usize::from(*p) < PLAYER_COUNT_MAX);
    let count = u8::try_from(b).ok().filter(|n| usize::from(*n) <= CODES_PER_PART);
    let marks = if request { 7 } else { 3 };
    let (Some(player), Some(count), true) = (player, count, c <= marks) else {
        return Err(LoadError::Malformed);
    };
    let (first, last, premade) = (c & 1 == 1, c & 2 == 2, c & 4 == 4);
    assert!(usize::from(count) <= CODES_PER_PART, "a part's codes");
    assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player slot");
    if request {
        return Ok(Action::CivilizationRequest { player, codes, count, first, last, premade });
    }
    Ok(Action::CivilizationPurchase { player, codes, count, first, last })
}

/// A tile as one word, x in the high half.
fn packed(tile: (u16, u16)) -> u32 {
    let word = u32::from(tile.0) << 16 | u32::from(tile.1);
    assert_eq!(word & 0xffff, u32::from(tile.1), "y in the low half");
    word
}

/// What a command writes after its three words: a chat line's bytes, a member's extra fields.
fn command_tail(w: &mut Writer<'_>, action: &Action) {
    let before = w.at;
    match *action {
        // A line is up to 64 bytes, and a field is at most eight: a byte at a time, as
        // `read_line_bytes` reads it back.
        Action::Chat { line } => line.bytes().iter().for_each(|byte| w.put(&[*byte])),
        Action::GroupMove { yaw, settings, .. } => {
            w.put(&yaw.to_le_bytes());
            w.put(&settings.to_le_bytes());
        }
        Action::Member { order, marks, .. } => w.put(&[order, marks]),
        Action::CastOn { tile, .. } => {
            w.put(&tile.0.to_le_bytes());
            w.put(&tile.1.to_le_bytes());
        }
        Action::CivilizationPurchase { codes, .. } | Action::CivilizationRequest { codes, .. } => {
            codes.iter().for_each(|code| w.put(&code.to_le_bytes()));
        }
        Action::BuildWall { tech, marks, .. } => {
            w.put(&tech.to_le_bytes());
            w.put(&[marks]);
        }
        _ => {}
    }
    assert!(w.at >= before, "only appends");
    let width = match *action {
        Action::Chat { line } => line.bytes().len(),
        Action::GroupMove { .. } => 6,
        Action::Member { .. } => 2,
        Action::CastOn { .. } => 4,
        Action::BuildWall { .. } => 5,
        Action::CivilizationPurchase { codes, .. } | Action::CivilizationRequest { codes, .. } => {
            2 * codes.len()
        }
        _ => 0,
    };
    assert_eq!(w.at - before, width, "each tail at its width");
}

/// The stats research changes (`research::change_stat`); every other field must still be the
/// base class's, which the assertion checks so that a new kind of change cannot be lost.
fn stat(w: &mut Writer<'_>, stats: &Class, base: &Class) {
    let restored = with_changes(base, stats);
    assert_eq!(restored, *stats, "research changed a field the save does not keep");
    w.put(&(stats.attack).to_bits().to_le_bytes());
    w.put(&(stats.reload_milliseconds).to_le_bytes());
    w.put(&(stats.range).to_bits().to_le_bytes());
    w.put(&(stats.line_of_sight).to_bits().to_le_bytes());
    w.put(&(stats.hit_points).to_le_bytes());
    w.put(&(stats.maximum_velocity).to_bits().to_le_bytes());
    stats.armor.iter().for_each(|a| w.put(&(*a).to_bits().to_le_bytes()));
    stats.gather_milliseconds.iter().for_each(|g| w.put(&(*g).to_le_bytes()));
    [stats.area_effect, stats.hero_morale, stats.carry_capacity]
        .iter()
        .for_each(|v| w.put(&v.to_bits().to_le_bytes()));
    w.put(&stats.mana_maximum.to_le_bytes());
    assert!((0.0..=1.0).contains(&stats.time_cut), "a share of the time");
    assert!((0.0..=1.0).contains(&stats.cost_cut), "a share of the price");
    [stats.repair_rate, stats.reach.0, stats.time_cut, stats.cost_cut]
        .iter()
        .for_each(|v| w.put(&v.to_bits().to_le_bytes()));
    assert!(usize::from(stats.upgrade_queued) <= crate::upgrades::QUEUE_MAX, "a bounded queue");
    stats.bought.chunks(8).for_each(|half| w.put(half));
    stats.upgrade_queue.chunks(8).for_each(|stats| w.put(stats));
    w.put(&[stats.upgrade_queued]);
    w.put(&stats.upgrade_milliseconds.to_bits().to_le_bytes());
    stat_powers(w, stats);
    stat_media(w, stats, base);
    assert!(stats.hit_points > 0 || !stats.present, "research keeps health positive");
}

/// The stats the later tech attributes, trigger class attributes, civilization slot 7 and
/// upgrade stat 8 change (save version 38).
fn stat_powers(w: &mut Writer<'_>, stats: &Class) {
    w.put(&stats.flight_milliseconds.to_le_bytes());
    w.put(&stats.mana_regeneration.to_le_bytes());
    w.put(&stats.healing_points.to_le_bytes());
    w.put(&stats.work_rate.to_bits().to_le_bytes());
    stats.area_effects.iter().for_each(|a| w.put(&a.to_le_bytes()));
    w.put(&[u8::from(stats.converts_priests), u8::from(stats.converts_buildings)]);
    w.put(&[u8::from(stats.herds_still)]);
    w.put(&stats.marker_height.to_bits().to_le_bytes());
    // Upgrade stat 15 raises it (`crate::upgrades::raise_stat`), from a purchase or a
    // scenario file's saved levels (version 263).
    w.put(&stats.transport_capacity.to_le_bytes());
    assert!(stats.work_rate.is_finite(), "a work period");
    assert!(stats.marker_height.is_finite(), "a height");
}

/// A class copy's media (`crate::media`, save version 81): a byte, 1 when any differs from the
/// class's, then the graphic, the button and the six sounds. The animations follow the graphic
/// from the rules' catalog on load, so they are not written.
fn stat_media(w: &mut Writer<'_>, stats: &Class, base: &Class) {
    let changed =
        stats.graphic != base.graphic || stats.button != base.button || stats.sounds != base.sounds;
    w.put(&[u8::from(changed)]);
    if changed {
        [stats.graphic, stats.button]
            .iter()
            .chain(&stats.sounds)
            .for_each(|v| w.put(&v.to_le_bytes()));
    }
    assert!(changed || stats.animations == base.animations, "animations follow the graphic");
    assert!(stats.sounds.len() == crate::classes::SOUND_SLOTS, "six sounds");
}

/// `base` with the fields research changes taken from `changed`.
fn with_changes(base: &Class, changed: &Class) -> Class {
    let class = Class {
        attack: changed.attack,
        reload_milliseconds: changed.reload_milliseconds,
        range: changed.range,
        line_of_sight: changed.line_of_sight,
        hit_points: changed.hit_points,
        maximum_velocity: changed.maximum_velocity,
        acceleration: changed.acceleration,
        maximum_angular_velocity: changed.maximum_angular_velocity,
        angular_acceleration: changed.angular_acceleration,
        // Derived from the top speed like the three above (`classes::set_speed`), which the
        // loader calls again, so it is checked here but not written.
        turret_speed: changed.turret_speed,
        armor: changed.armor,
        gather_milliseconds: changed.gather_milliseconds,
        bought: changed.bought,
        area_effect: changed.area_effect,
        hero_morale: changed.hero_morale,
        carry_capacity: changed.carry_capacity,
        mana_maximum: changed.mana_maximum,
        repair_rate: changed.repair_rate,
        reach: changed.reach,
        time_cut: changed.time_cut,
        cost_cut: changed.cost_cut,
        upgrade_queue: changed.upgrade_queue,
        upgrade_queued: changed.upgrade_queued,
        upgrade_milliseconds: changed.upgrade_milliseconds,
        flight_milliseconds: changed.flight_milliseconds,
        mana_regeneration: changed.mana_regeneration,
        healing_points: changed.healing_points,
        work_rate: changed.work_rate,
        area_effects: changed.area_effects,
        converts_priests: changed.converts_priests,
        converts_buildings: changed.converts_buildings,
        herds_still: changed.herds_still,
        marker_height: changed.marker_height,
        transport_capacity: changed.transport_capacity,
        graphic: changed.graphic,
        animations: changed.animations,
        button: changed.button,
        sounds: changed.sounds,
        ..*base
    };
    assert_eq!(class.present, base.present);
    assert_eq!(class.tech_id, base.tech_id, "research never changes what makes a class");
    class
}

/// An order as its tag and word (`read_order` reads them back).
fn order_words(order: Order) -> (u8, u32) {
    let words = match order {
        Order::Idle => (0u8, 0u32),
        Order::Move { goal } => (1, u32::from(goal.0) << 16 | u32::from(goal.1)),
        Order::Attack { target } => (2, target),
        Order::AttackGround { point } => (5, u32::from(point.0) << 16 | u32::from(point.1)),
    };
    assert!(words.0 <= 5, "a tag read_order knows");
    assert!(order != Order::Idle || words == (0, 0), "nothing for idle");
    words
}

/// The alive byte of a unit made a copy of another and left with no hit points
/// (`crate::unit_copy`), which only such a one may be, a building apart. The copies' own list
/// ([`copied_units`]) is read long after the units are checked.
const COPY_AT_NONE: u8 = 2;

fn unit(w: &mut Writer<'_>, world: &World<'_>, u: &Unit) {
    covered::unit(u);
    w.put(&(u.id).to_le_bytes());
    w.put(&(u.class).to_le_bytes());
    w.put(&[u.owner]);
    // Of the living, a copy that stands with no hit points says so (version 347).
    w.put(&[if u.spent() && u.copied { COPY_AT_NONE } else { u8::from(u.alive) }]);
    w.put(&(u.x).to_bits().to_le_bytes());
    w.put(&(u.y).to_bits().to_le_bytes());
    w.put(&(u.hit_points).to_le_bytes());
    let (tag, value) = order_words(u.order);
    w.put(&[tag]);
    w.put(&(value).to_le_bytes());
    let words = [u.reload_milliseconds.to_le_bytes(), u.load.to_le_bytes(), u.amount.to_le_bytes()];
    words.iter().for_each(|v| w.put(v));
    w.put(&[u.load_type]);
    [u.timer_milliseconds, u.scan_milliseconds, u.production_milliseconds]
        .into_iter()
        .for_each(|v| w.put(&(v).to_le_bytes()));
    // A begun foundation (version 97).
    // And a site's paid byte (version 152).
    // And whether it may be deleted (version 172).
    let flags = [u.returning, u.foundation, u.frozen, u.held, u.arrived, u.begun, u.unpaid];
    for flag in flags {
        w.put(&[u8::from(flag)]);
    }
    // And the contagions' marks on it, above that byte's lowest bit (version 338).
    assert!(u.afflictions & !AFFLICTIONS == 0, "the contagions' bits alone");
    w.put(&[u8::from(u.undeletable) | u.afflictions << 1]);
    // The production queue: its length, then each item (version 83; before, six places). One
    // past a byte is the byte's last value, then the length itself (version 307).
    if let Some(short) = u8::try_from(u.queue_length).ok().filter(|n| *n < LONG_QUEUE) {
        w.put(&[short]);
    } else {
        w.put(&[LONG_QUEUE]);
        w.put(&u.queue_length.to_le_bytes());
    }
    for item in world.queue(u) {
        let (tag, value) = match *item {
            Item::Empty => (0u8, 0u16),
            Item::Unit(class) => (1, class),
            Item::Research(tech) => (2, tech),
        };
        w.put(&[tag]);
        w.put(&(value).to_le_bytes());
    }
    w.put(&(u.action).to_le_bytes());
    goal_queue(w, u, world.goals_queued(u));
    queued_spots(w, world.spots_queued(u));
    let (cx, cy) = u.contact.map_or((-1.0, -1.0), |c| c);
    w.put(&[u8::from(u.contact.is_some())]);
    // The point, its yaw (version 202); after the attacker, the goal's stamp (version 208).
    [cx, cy, u.contact_yaw].iter().for_each(|f| w.put(&f.to_bits().to_le_bytes()));
    w.put(&[u8::from(u.attacker.is_some())]);
    [u.attacker.unwrap_or(0), u.goal_stamp].iter().for_each(|v| w.put(&v.to_le_bytes()));
    [u.yaw, u.speed, u.yaw_rate, u.z].iter().for_each(|v| w.put(&v.to_bits().to_le_bytes()));
    animation_state(w, u);
    // Where it stood as a trigger took it off the map (version 194, `crate::stood`).
    [u.stood.0, u.stood.1].iter().for_each(|f| w.put(&f.to_bits().to_le_bytes()));
    // The body, its rot timer, its scale (version 115) and its collision radius (version 157).
    [u.corpse.to_le_bytes(), u.rot.to_le_bytes()].iter().for_each(|b| w.put(b));
    w.put(&u.scale.to_bits().to_le_bytes());
    w.put(&u.collision_radius.to_bits().to_le_bytes());
    w.put(&u.mana.to_le_bytes());
    w.put(&u.conversion_start.to_le_bytes());
    w.put(&[u.morale, u.shielded, u.heartened, u.shaken]);
    w.put(&[u8::from(u.cloaked), u8::from(u.hidden), u.cloak_range]);
    w.put(&u.opacity.to_bits().to_le_bytes());
    w.put(&u.wonder_since.to_le_bytes());
    // Whether its owner lists it as a wonder, apart from the stamp (version 152).
    w.put(&[u8::from(u.wonder_listed)]);
    w.put(&u.pace.to_le_bytes());
    w.put(&[u.lane]);
    // Its slot in its last group move's formation, its group and its rank there (version 137).
    match u.formation_slot {
        Some(slot) => put_group_word(w, slot),
        None => w.put(&[NO_SLOT]),
    }
    w.put(&u.group.to_le_bytes());
    put_group_word(w, u.group_rank);
    // The point it claims in its group (version 146).
    let (x, y, z) = u.claim.unwrap_or((0.0, 0.0, 0.0));
    w.put(&[u8::from(u.claim.is_some())]);
    [x, y, z].iter().for_each(|f| w.put(&f.to_bits().to_le_bytes()));
    // The group move's first path cap (version 128).
    let (x, y, z) = u.capped.unwrap_or((0, 0, 0));
    w.put(&[u8::from(u.capped.is_some())]);
    [x, y, z].iter().for_each(|word| w.put(&word.to_le_bytes()));
    w.put(&u.kills.to_le_bytes());
    // The crowding count (version 146).
    w.put(&u.crowding.to_le_bytes());
    // The morale-from-buildings counts (version 179).
    w.put(&packed_houses(u));
    // Where its area effects stood at the last beat (version 239).
    let (x, y) = u.area_point.unwrap_or((0.0, 0.0));
    w.put(&[u8::from(u.area_point.is_some())]);
    [x, y].iter().for_each(|f| w.put(&f.to_bits().to_le_bytes()));
    w.put(&[u.stance.unwrap_or(u8::MAX)]);
    put_rallies(w, u);
    u.marks.iter().for_each(|m| w.put(&m.to_le_bytes()));
    w.put(&u.selected.to_le_bytes());
    w.put(&[u8::from(u.deleted)]);
    // Each waypoint as x then y, little-endian: one word, x in its low half.
    let word = |(x, y): &(u16, u16)| u32::from(*x) | u32::from(*y) << 16;
    u.waypoints.iter().for_each(|point| w.put(&word(point).to_le_bytes()));
    w.put(&[u.waypoint_count]);
    w.put(&[u.waypoint_next]);
    u.waypoint_lengths.iter().for_each(|l| w.put(&l.to_bits().to_le_bytes()));
    w.put(&u.waypoint_base.to_bits().to_le_bytes());
    // The snapped waypoint: its index (255 for none) and its point.
    for (at, x, y) in [u.snapped, u.snapped_near].map(|s| s.unwrap_or((u8::MAX, 0.0, 0.0))) {
        w.put(&[at]);
        [x, y].iter().for_each(|f| w.put(&f.to_bits().to_le_bytes()));
    }
    w.put(&[u.order_code]);
    w.put(&u.head_on_until.to_le_bytes());
    w.put(&u.blocked_ms.to_le_bytes());
    w.put(&u.blocked_before_ms.to_le_bytes());
    w.put(&[u.physics.code()]);
    short_path(w, u.short_path);
    approach(w, u.approach);
    lead_height(w, u.lead_height);
    carriage(w, (world, u));
    assert!(usize::from(u.queue_length) <= QUEUE_MAX);
}

/// The last listing stamp, the unit count, then every unit, each with its listing stamp and
/// contact list, newest first (`crate::contacts`).
fn units(w: &mut Writer<'_>, world: &World<'_>) {
    w.put(&world.contacts.listings.to_le_bytes());
    w.put(&world.contacts.regions.to_le_bytes());
    w.put(&(world.unit_count).to_le_bytes());
    for (index, u) in (0..world.unit_count).zip(world.units()) {
        unit(w, world, u);
        contacts(w, world, index);
    }
    assert!(world.units().iter().all(|u| u.listed <= world.contacts.listings), "stamps given");
    assert!(world.units().iter().all(|u| u.regioned <= world.contacts.regions), "stamps given");
    assert!(world.unit_count as usize <= world.units.len(), "units of the table");
}

/// Unit `index`'s listing stamp and its contacts' slots, newest first (read back in
/// `read_contacts`).
fn contacts(w: &mut Writer<'_>, world: &World<'_>, index: u32) {
    let mut slots = [0u32; CONTACTS_SAVED_MAX];
    let count = world.contacts_of(index, &mut slots);
    assert!(count < CONTACTS_SAVED_MAX, "a list shorter than the pool's share for two units");
    w.put(&world.units()[crate::map::index(index)].listed.to_le_bytes());
    w.put(&world.units()[crate::map::index(index)].regioned.to_le_bytes());
    w.put(&u16::try_from(count).expect("bounded").to_le_bytes());
    slots[..count].iter().for_each(|slot| w.put(&slot.to_le_bytes()));
    assert!(slots[..count].iter().all(|slot| *slot < world.unit_count), "slots of the table");
}

/// The longest contact list a save holds: more than any list the pool can build.
const CONTACTS_SAVED_MAX: usize = 4096;

/// Reads unit `index`'s listing stamp and contact list; with `write`, rebuilds the list in its
/// saved order from the pool. Returns the stamp and the list's length.
fn read_contacts(
    world: &mut World<'_>,
    r: &mut Reader<'_>,
    (index, count, (listings, regions)): (u32, u32, (u32, u32)),
    write: bool,
) -> Result<(u32, u32), LoadError> {
    let (listed, regioned) = (r.u32()?, r.u32()?);
    let length = u16::from_le_bytes(r.take()?);
    if listed > listings || regioned > regions || usize::from(length) >= CONTACTS_SAVED_MAX {
        return Err(LoadError::Malformed);
    }
    if write {
        // A save from before 2026-12-21 stamps units the table never holds (`crate::regions`).
        let object = world.units[crate::map::index(index)].class;
        let class = &world.rules.classes[usize::from(object)];
        let listed = crate::regions::enters(class, object);
        world.units[crate::map::index(index)].regioned = if listed { regioned } else { 0 };
    }
    let mut tail = index;
    for _ in 0..length {
        let slot = r.u32()?;
        if slot >= count || slot == index {
            return Err(LoadError::Malformed);
        }
        if write {
            tail = world.append_contact(tail, slot).ok_or(LoadError::Malformed)?;
        }
    }
    assert!(listed <= listings, "checked above");
    assert!(!write || length == 0 || tail != index, "a list rebuilt");
    Ok((listed, u32::from(length)))
}

/// A unit's garrison count, the garrison it is bound for, its state with a transport, and how
/// far it stands open as a gate (read back by `read_carriage`).
fn carriage(w: &mut Writer<'_>, (world, u): (&World<'_>, &Unit)) {
    w.put(&u.garrison.to_le_bytes());
    w.put(&u.garrison_into.unwrap_or(u32::MAX).to_le_bytes());
    let (tag, word) = u.ferry.words();
    w.put(&[tag]);
    w.put(&word.to_le_bytes());
    if u.gate_open.to_bits() == 0 {
        w.put(&[0]);
    } else {
        w.put(&[GATE_FLOAT]);
        w.put(&u.gate_open.to_bits().to_le_bytes());
    }
    w.put(&u.boarded.to_le_bytes());
    // The approach points a save before version 304 keeps here are in the unload goals now.
    for _ in 0..UNLOAD_POINTS_BYTES / 4 {
        w.put(&[0; 4]);
    }
    w.put(&u.container.to_le_bytes());
    w.put(&u.next.to_le_bytes());
    w.put(&u.heal_search.to_bits().to_le_bytes());
    w.put(&u.regeneration_milliseconds.to_le_bytes());
    w.put(&u.mana_milliseconds.to_le_bytes());
    // An airplane that takes no commands is the second bit, which no save before version 274 set.
    w.put(&[u.bank, u8::from(u.locked) | u8::from(u.deaf) << 1, u.water_mode]);
    w.put(&u.push.0.to_bits().to_le_bytes());
    w.put(&u.push.1.to_bits().to_le_bytes());
    w.put(&u.flight_milliseconds.to_le_bytes());
    // A bomber's rounds (version 201).
    w.put(&u.ammunition.to_le_bytes());
    w.put(&u.airport.unwrap_or(u32::MAX).to_le_bytes());
    // Its queue and stamp there, until version 305 (`air_places`).
    w.put(&[u8::from(u.cleared), 0]);
    w.put(&0u32.to_le_bytes());
    // An airport's place in its air traffic control (version 222).
    w.put(&u.registered.to_le_bytes());
    u.sorties.iter().for_each(|sortie| goal(w, sortie));
    // Which of its commands are timed, then each timer (version 234). Its top bit says that how
    // many of each queue's goals a load made comes before them (version 339).
    let timed: u8 = (0..).zip(u.rally_timers).fold(0, |m, (k, t)| m | u8::from(t.is_some()) << k);
    let loaded = u.loaded_commands != [0; 3];
    let made = u.goals_made != [0; 4];
    let made_bit = if made { GOALS_MADE } else { 0 };
    w.put(&[timed | made_bit | if loaded { LOADED_COMMANDS } else { 0 }]);
    if loaded {
        w.put(&u.loaded_commands);
    }
    if made {
        u.goals_made.iter().for_each(|at| w.put(&at.to_le_bytes()));
    }
    for (start, duration) in u.rally_timers.into_iter().flatten() {
        w.put(&start.to_le_bytes());
        w.put(&duration.to_le_bytes());
    }
    w.put(&u.launch.unwrap_or(u32::MAX).to_le_bytes());
    w.put(&u.activation.to_le_bytes());
    // Startled from a forest since version 157.
    w.put(&[u8::from(u.leaving), u8::from(u.startled)]);
    w.put(&u.place.unwrap_or(u32::MAX).to_le_bytes());
    // The waiting spot: a flag, then its point and height (version 132).
    let (x, y, z) = u.spot.unwrap_or((0.0, 0.0, 0.0));
    w.put(&[u8::from(u.spot.is_some())]);
    [x, y, z].iter().for_each(|v| w.put(&v.to_bits().to_le_bytes()));
    // The hit points seen at the last update (version 181).
    w.put(&u.seen_hit_points.to_le_bytes());
    w.put(&[u.build_count]);
    u.builds[..usize::from(u.build_count)].iter().for_each(|site| w.put(&site.to_le_bytes()));
    w.put(&u.last_gathered.unwrap_or(u32::MAX).to_le_bytes());
    given_up(w, u);
    repath_state(w, u);
    chain(w, (world, u));
    // An airplane's goal queue 1 and its timer (version 166, `crate::queue_one`).
    goal(w, &u.queue_one);
    let (start, duration) = u.queue_one_timer.unwrap_or((0, 0));
    w.put(&[u8::from(u.queue_one_timer.is_some())]);
    w.put(&start.to_le_bytes());
    w.put(&duration.to_le_bytes());
    // The turret angles (`EEComplexUnit::Save`'s list at `+0x204`), every slot (version 80).
    u.turret_angles.iter().for_each(|a| w.put(&a.to_bits().to_le_bytes()));
    // A flier's attitude (`crate::flight`): pitch, pitch rate, cruise altitude, bob phase
    // (version 97).
    u.attitude.words().iter().for_each(|word| w.put(&word.to_le_bytes()));
    // An airplane's waypoints' heights (`crate::airplane`, version 97).
    u.waypoint_heights.iter().for_each(|h| w.put(&h.to_bits().to_le_bytes()));
    // The weapon mount (`crate::models`, version 104).
    w.put(&[u.weapon_mount]);
    // A building's next ship exit angle (version 198, `crate::ship_exit`).
    w.put(&u.exit_angle.to_bits().to_le_bytes());
    // A flier's tile off the map (version 204, `crate::off_map`): a flag, then the tile.
    // Or the flag 2, a building's tile on its middle; or 3, or 4 for a class of one tile, the
    // tile its file gave it (`crate::units::KeptTile`).
    assert!(u.off_map.is_none() || u.kept_tile.is_none(), "one place keeps its tile");
    let kept = u.kept_tile.map(|kept| (3 + u8::from(kept.single), kept.tile));
    let middle = u.tile_on_middle.then_some((2, (0, 0)));
    let off = u.off_map.map(|tile| (1, tile));
    let (flag, (off_x, off_y)) = off.or(middle).or(kept).unwrap_or((0, (0, 0)));
    w.put(&[flag]);
    w.put(&off_x.to_le_bytes());
    w.put(&off_y.to_le_bytes());
    // A sea animal's kept yaw under a levelled transformation (version 217, `crate::submerged`).
    // With it, its computer player's hold (version 223, `crate::computer`), bit 1.
    // Bit 2 a land unit's held tilt (version 263), whose two angles follow.
    let held = u8::from(u.held_tilt.is_some()) << 2;
    // Bit 3 the graphic it was made with (version 343), which comes last, only then.
    let made = u8::from(u.made_graphic != 0) << 3;
    // Bit 4 how far below 0 its hit points are (version 347, `Unit::sunk`), after that one.
    let made = made | u8::from(u.sunk != 0) << 4;
    // Bit 5 the resource type a trigger gave it (version 347, `Unit::given_type`).
    let made = made | u8::from(u.given_type != 0) << 5;
    // Bit 6 the axes of its file it stands by (version 347, `crate::file_axes`), the last.
    let made = made | u8::from(u.stands_by().is_some()) << 6;
    w.put(&[u8::from(u.kept_yaw.is_some()) | u8::from(u.computer_hold) << 1 | held | made]);
    w.put(&u.kept_yaw.unwrap_or(0.0).to_bits().to_le_bytes());
    let (pitch, roll) = u.held_tilt.unwrap_or((0.0, 0.0));
    w.put(&pitch.to_bits().to_le_bytes());
    w.put(&roll.to_bits().to_le_bytes());
    if u.made_graphic != 0 {
        w.put(&u.made_graphic.to_le_bytes());
    }
    if u.sunk != 0 {
        w.put(&u.sunk.to_le_bytes());
    }
    if u.given_type != 0 {
        w.put(&[u.given_type]);
    }
    for axis in u.stands_by().iter().flat_map(|axes| axes.iter()) {
        w.put(&axis.to_bits().to_le_bytes());
    }
    assert!(u.push.0.is_finite() && u.push.1.is_finite(), "pushes are numbers");
    // Its airport may be any unit, itself too: ReturnToBase tests none (004bc0f7).
    assert!((0.0..=1.0).contains(&u.gate_open), "between closed and open");
    assert!(tag != 0 || word == 0, "no transport, no word");
    assert!(u.bank <= 2, "none, right or left");
}

/// Goal queue 0: the head, then a count and each goal behind it, nearest first. A count that does
/// not fit below [`LONG_QUEUE`] follows that byte as two (version 332).
fn goal_queue(w: &mut Writer<'_>, u: &Unit, queued: &[Goal]) {
    let start = w.at;
    goal(w, &u.goal);
    if let Some(short) = u8::try_from(queued.len()).ok().filter(|n| *n < LONG_QUEUE) {
        w.put(&[short]);
    } else {
        w.put(&[LONG_QUEUE]);
        w.put(&u16::try_from(queued.len()).expect("at most QUEUED_MAX").to_le_bytes());
    }
    queued.iter().for_each(|g| goal(w, g));
    assert!(queued.len() <= crate::behavior::QUEUED_MAX, "a bounded queue");
    assert!(w.at > start, "the head at least");
}

/// Each waiting goal's point (version 181): a flag, then the point's three floats when set.
fn queued_spots(w: &mut Writer<'_>, spots: &[crate::goal_queues::Spot]) {
    let start = w.at;
    for spot in spots {
        w.put(&[u8::from(spot.is_some())]);
        if let Some((x, y, z)) = *spot {
            [x, y, z].iter().for_each(|v| w.put(&v.to_bits().to_le_bytes()));
        }
    }
    assert!(spots.len() <= crate::behavior::QUEUED_MAX, "a bounded queue");
    assert!(w.at - start >= spots.len(), "a flag a goal at least");
}

fn goal(w: &mut Writer<'_>, goal: &Goal) {
    let (tag, a, b) = goal.target.words();

    w.put(&[tag]);
    w.put(&(a).to_le_bytes());
    w.put(&(b).to_le_bytes());
    w.put(&[u8::from(goal.player)]);
    w.put(&[goal.attempts]);
    // A location or the ground at an exact point (tags 12 and 17) carries the point's three
    // floats, a heal (18) its place's, a patrol to a lost point (19) its tile and height, an
    // unload (20) its two approach points, a passenger's load (21) its own set's words.
    if let Some((x, y, z)) = goal.target.place_words() {
        w.put(&x.to_le_bytes());
        w.put(&y.to_le_bytes());
        w.put(&z.to_le_bytes());
    }
    // A location carries its facing: the yaw's bits and whether it is required.
    if let Target::Location { facing, .. } = goal.target {
        w.put(&facing.yaw.to_le_bytes());
        w.put(&[facing.flags()]);
    }
    // A build goal carries the class it was made with (version 181).
    if let Some(class) = goal.target.build_class() {
        w.put(&class.to_le_bytes());
    }
    assert!(tag <= crate::behavior::TAG_MAX, "a known goal tag");
    assert!(tag != 0 || !goal.player, "an empty goal is nobody's order");
}

/// Restores a save into `world`, which must be built from the same scenario, rules and unit
/// scripts. It may have been played: a quick load, the load screen and Restart Game load over the
/// game going on, whose queued commands (a computer player's for the next tick, almost always)
/// go with it. Every field is checked before the world is touched, so a bad save leaves the
/// world as it was, its queue with it.
pub fn load(world: &mut World<'_>, bytes: &[u8]) -> Result<(), LoadError> {
    // A dry run checks the whole save; then the real one writes.
    check(world, bytes)?;
    world.drop_commands();
    read(world, bytes, true)?;
    // A game in play has run what its file owed at its start.
    world.owed_ticks.0 = 0;
    assert_eq!(&bytes[..4], &MAGIC);
    assert!(world.unit_count <= u32::try_from(world.units.len()).expect("bounded"));
    Ok(())
}

/// A dry run over a whole save, which leaves the world ready for the real one: before version 298
/// a world loaded from an original's save had every slot, whoever the file held, and the port's
/// save of it says so, so the world takes as many. A save it refuses leaves the world its own.
fn check(world: &mut World<'_>, bytes: &[u8]) -> Result<(), LoadError> {
    let slots = world.player_count();
    if let Some(count) = older_slots(bytes).filter(|count| *count > slots) {
        world.set_player_slots(count);
    }
    let checked = read(world, bytes, false);
    if checked.is_err() {
        world.set_player_slots(slots);
    }
    assert!(checked.is_ok() || world.player_count() == slots, "as it was");
    assert!(world.player_count() >= slots, "slots only join");
    checked
}

/// The players a save of before version 298 says its world has, from its shape.
fn older_slots(bytes: &[u8]) -> Option<u8> {
    let word = |at: usize| {
        let word = bytes.get(at..at + 4)?.first_chunk::<4>()?;
        Some(u32::from_le_bytes(*word))
    };
    let (version, count) = (word(4)?, word(12)?);
    let count = u8::try_from(count).ok().filter(|c| usize::from(*c) <= PLAYER_COUNT_MAX)?;
    assert!(usize::from(count) <= PLAYER_COUNT_MAX, "a slot each");
    (version < 298 && count > 0).then_some(count)
}

/// Each player's unit list (version 155, `crate::owner_lists`): per player its length, then
/// each slot from the head with its bucket. Each slot is a unit of the table's on no other
/// list, its owner's and not deleted, and every unit not deleted is on its owner's list. A
/// path point is its node (`POINT_NODE` and its entry) and its bucket, then its id (version
/// 177).
fn read_owner_lists(
    world: &mut World<'_>,
    r: &mut Reader<'_>,
    (write, count, version): (bool, u32, u32),
) -> Result<(), LoadError> {
    if write {
        world.clear_owner_lists();
    }
    let point_node = crate::owner_lists::POINT_NODE;
    let total_max = count + u32::try_from(crate::owner_lists::POINTS_LISTED_MAX).expect("small");
    let mut total = 0u32;
    for player in 0..PLAYER_COUNT_MAX {
        let length = r.u32()?;
        total =
            total.checked_add(length).filter(|t| *t <= total_max).ok_or(LoadError::Malformed)?;
        for _ in 0..length {
            let (slot, bucket) = (r.u32()?, r.u32()?);
            let point = slot >= point_node;
            if (!point && slot >= count) || crate::map::index(bucket) >= crate::owner_lists::BUCKETS
            {
                return Err(LoadError::Malformed);
            }
            let player = u8::try_from(player).expect("small");
            let listed = if point {
                let id = r.u32()?;
                r.checks().owner_point(player, slot, (id, bucket))
                    && (!write || world.list_append_point(player, slot, (id, bucket)))
            } else {
                r.checks().owner_unit(player, slot, bucket)
                    && (!write || world.list_append(player, slot, bucket))
            };
            if !listed {
                return Err(LoadError::Malformed);
            }
        }
    }
    if !r.checks().lists_hold() || write && !world.owner_lists_hold() {
        return Err(LoadError::Malformed);
    }
    assert!(total <= total_max, "each unit and point once at most");
    assert!(!write || world.owner_lists.lists_total() == total, "every listed unit read");
    assert!(!write || world.owner_lists_hold(), "every unit listed");
    // The world's list follows the players' (`crate::unit_list`).
    read_unit_list(world, r, (write, count))?;
    read_point_places(world, r, (write, version))
}

/// The towns' patrol points' places on the world's list, in the table's order (version 319); an
/// older save kept no point on it, so its points are placed now ([`World::list_older_points`]).
fn read_point_places(
    world: &mut World<'_>,
    r: &mut Reader<'_>,
    (write, version): (bool, u32),
) -> Result<(), LoadError> {
    let count = r.checks().town_points;
    assert!(usize::from(count) <= crate::start::TOWN_POINTS_MAX, "a bounded table");
    assert!(!write || world.town_points().len() == usize::from(count), "the points read");
    if version < 319 {
        // As many of them as there are places, which an older save's few groups never pass.
        let points = usize::from(count) + crate::map::index(r.checks().patrol_points);
        if points > crate::unit_list::POINT_PLACES {
            return Err(LoadError::Malformed);
        }
        if write {
            world.list_older_points();
        }
        return Ok(());
    }
    for at in 0..usize::from(count) {
        let list_place = read_list_place(world, r, write)?;
        if write {
            world.patrols.town.points[at].list_place = list_place;
        }
    }
    Ok(())
}

/// The world's list of complex units (version 195, `crate::unit_list`): its length, then each
/// slot from the first with its key, every one a unit of the table or a projectile's place
/// (version 206, with its tile y), once.
#[allow(clippy::large_stack_arrays, reason = "the places kept, as a game loads")]
fn read_unit_list(
    world: &mut World<'_>,
    r: &mut Reader<'_>,
    (write, count): (bool, u32),
) -> Result<(), LoadError> {
    let stated = crate::map::index(r.checks().places_stated);
    let places = u32::try_from(crate::unit_list::PROJECTILE_PLACES).expect("a few places");
    let (shots, version) = (crate::unit_list::SHOT_PLACES, r.version());
    let had = match version {
        LONG_PATROLS_VERSION.. => stated,
        319.. => shots + crate::unit_list::OLDER_POINT_PLACES,
        _ => shots,
    };
    let length = r.u32()?;
    if had > crate::unit_list::PROJECTILE_PLACES || length > count + places {
        return Err(LoadError::Malformed);
    }
    if write {
        world.unit_list.reset();
    }
    let mut last = None;
    for _ in 0..length {
        let (word, key) = (r.u32()?, r.i32()?);
        let slot = crate::unit_list::slot_saved(word, had).ok_or(LoadError::Malformed)?;
        let projectile =
            (crate::units::UNIT_COUNT_MAX..crate::units::UNIT_COUNT_MAX + places).contains(&slot);
        let row = if projectile { r.i32()? } else { 0 };
        if slot >= count && !projectile || !r.checks().list_slot(slot) {
            return Err(LoadError::Malformed);
        }
        if write {
            if !world.unit_list.append(slot, (key, row), last) {
                return Err(LoadError::Malformed);
            }
            last = Some(slot);
        }
    }
    let free = crate::map::index(r.u32()?);
    if free > crate::unit_list::PROJECTILE_PLACES {
        return Err(LoadError::Malformed);
    }
    // A save of before version 319 has the projectiles' places alone, taken or free, and one of
    // before version 347 fewer of the patrol points': the rest are free, and taken after its own.
    // One with every place says no less, whatever its version.
    let held = free + crate::map::index(r.checks().projectiles);
    if held != crate::unit_list::PROJECTILE_PLACES && held != had {
        return Err(LoadError::Malformed);
    }
    let added = crate::unit_list::PROJECTILE_PLACES - held;
    let mut kept = [0u16; crate::unit_list::PROJECTILE_PLACES];
    for (at, place) in kept[..added].iter_mut().enumerate() {
        *place = u16::try_from(held + added - 1 - at).expect("a place fits a word");
    }
    for place in kept.iter_mut().skip(added).take(free) {
        *place = r.u16()?;
    }
    let free_places = &kept[..added + free];
    if !r.checks().free_places(free_places)
        || write && !world.unit_list.set_free_places(free_places)
    {
        return Err(LoadError::Malformed);
    }
    assert!(length <= count + places, "a place a unit at most");
    assert!(!write || world.unit_list.len() == length, "every slot read");
    Ok(())
}

/// The players in use (version 128), the file's computer kinds (version 138) and the seats a
/// person took from them (version 219): at least the world's slot, at most every slot; the
/// world's slot is no computer and nobody's seat.
fn read_players_in_use(
    world: &mut World<'_>,
    r: &mut Reader<'_>,
    write: bool,
) -> Result<(), LoadError> {
    let in_use = u8::from_le_bytes(r.take()?);
    if in_use == 0 || usize::from(in_use) > PLAYER_COUNT_MAX {
        return Err(LoadError::Malformed);
    }
    let computer_kinds = u32::from_le_bytes(r.take()?);
    if computer_kinds & 1 != 0 {
        return Err(LoadError::Malformed);
    }
    let replaced = u32::from_le_bytes(r.take()?);
    if replaced & 1 != 0 || replaced & computer_kinds != 0 {
        return Err(LoadError::Malformed);
    }
    if write {
        world.players_in_use = in_use;
        world.computer_kinds = computer_kinds;
        world.replaced = replaced;
        world.count_for_shares();
    }
    assert!(in_use >= 1, "the world's slot at least");
    assert_eq!(computer_kinds & 1, 0, "the world is no computer");
    Ok(())
}

/// The game's rules: how it is won, its options' flags (`crate::world_options`,
/// `crate::scenario_game`), a cinematic's end due and the gathering factor.
fn read_rules(world: &mut World<'_>, r: &mut Reader<'_>, write: bool) -> Result<(), LoadError> {
    let (conquest, over, wonders) = (r.bool()?, r.bool()?, u8::from_le_bytes(r.take()?));
    let options = crate::world_options::WorldOptions::from_bytes(r.take()?);
    let scenario_game = r.bool()?;
    let cinematic_end_due = r.bool()?;
    let gather_factor = r.f32()?;
    if !(gather_factor.is_finite() && gather_factor >= 0.0) {
        return Err(LoadError::Malformed);
    }
    if write {
        (world.conquest, world.over, world.wonders_needed) = (conquest, over, wonders);
        world.options = options;
        world.scenario_game = scenario_game;
        world.cinematic_end_due = cinematic_end_due;
        world.gather_factor = gather_factor;
        assert_eq!(world.scenario_game(), scenario_game, "as saved");
    }
    assert!(gather_factor >= 0.0, "no negative factor");
    Ok(())
}

/// Reads the [`shape`] a save was made with: the classes it has a copy of a player.
fn read_shape(world: &World<'_>, r: &mut Reader<'_>) -> Result<usize, LoadError> {
    let [side, players, classes, _, techs] = shape(world);
    let saved = [r.u32()?, r.u32()?, r.u32()?, r.u32()?, r.u32()?];
    if [saved[0], saved[1], saved[4]] != [side, players, techs] {
        return Err(LoadError::Shape);
    }
    if saved[2] > classes {
        return Err(LoadError::Shape);
    }
    r.checks().places_stated = saved[3];
    assert!(classes > 0 || saved[2] == 0, "a table of classes");
    Ok(crate::map::index(saved[2]))
}

fn read(world: &mut World<'_>, bytes: &[u8], write: bool) -> Result<(), LoadError> {
    let mut checks = checks::Checks::new();
    let mut r = Reader { bytes, at: 0, checks: Some(&mut checks), queued: None, far: None };
    let (magic, version) = (r.take::<4>()?, r.u32()?);
    if magic != MAGIC || !(OLDEST..=VERSION).contains(&version) {
        return Err(LoadError::NotASave);
    }
    let classes = read_shape(world, &mut r)?;
    let (tick, random, searches) = (r.u32()?, r.u32()?, r.u32()?);
    r.checks().saved_tick(tick);
    let (rate, speed, clock, area_beat) = (r.u32()?, r.f32()?, r.f32()?, r.f32()?);
    let rates = crate::time::RATE_MIN..=crate::time::RATE_MAX;
    let speeds = crate::time::SPEED_MIN..=crate::time::SPEED_MAX;
    let clocks = 0.0..crate::time::CLOCK_MILLISECONDS_MAX;
    let timed = clocks.contains(&clock) && clocks.contains(&area_beat);
    if !rates.contains(&rate) || !speeds.contains(&speed) || !timed {
        return Err(LoadError::Malformed);
    }
    let cinematic = r.bool()?;
    let chosen: [u8; crate::models::SHARED_MAX] = r.take()?;
    let mut references = [0u64; crate::media_references::REFERENCE_WORDS];
    for word in &mut references {
        *word = u64::from_le_bytes(r.take()?);
    }
    if write {
        world.cinematic = cinematic;
        if let Some(table) = world.models.as_mut() {
            table.chosen = chosen;
        }
        world.media_references = references;
        world.load_counters(tick, random, searches);
        let step = crate::time::Step::new(rate, speed);
        world.load_time(step, crate::time::Clock::at(clock));
        world.area_beat = area_beat;
        // The searches counter goes back to the save's, but a world that played on past it
        // (Restart, a reload) keeps the later searches' stamps in its path storage, which a new
        // search with the same generation would take for tiles already visited. Zero is the
        // stamp of a tile no search has visited.
        world.path.stamp.fill(0);
        forget_phase(world);
        assert_eq!(world.random_state(), random, "the generator resumes at the saved word");
        assert!(world.path.stamp.iter().all(|s| *s == 0), "no search remembered");
    }
    read_players(world, &mut r, write)?;
    read_pending(world, &mut r, write)?;
    read_stats(world, &mut r, (write, version), classes)?;
    let groups = read_patrols(world, &mut r, version)?;
    let own = groups.live().filter(|(_, group, _)| !group.town);
    r.checks().patrol_points = own.map(|(_, group, _)| u32::from(group.count)).sum();
    read_town_points(world, &mut r, (write, version))?;
    read_explorations(world, &mut r, write)?;
    read_queue_tails(world, &mut r, write)?;
    let (count, activations) = read_units(world, &mut r, (write, &groups))?;
    read_owner_lists(world, &mut r, (write, count, version))?;
    let counters = world.map.counters().len();
    for at in 0..counters {
        let value = u16::from_le_bytes(r.take()?);
        if write {
            world.map.counters_mut()[at] = value;
        }
    }
    read_heights(world, &mut r, write)?;
    read_stale_lowest(world, &mut r, (write, version))?;
    read_shots(world, &mut r, (write, version), activations)?;
    read_calamities(world, &mut r, (version, write))?;
    read_rules(world, &mut r, write)?;
    read_variant(world, &mut r, write)?;
    read_tech_nodes(world, &mut r, write)?;
    read_intelligence(world, &mut r, write)?;
    read_groups(world, &mut r, (write, version))?;
    read_estates(world, &mut r, (write, version))?;
    read_computer_state(world, &mut r, (write, version))?;
    read_records(world, &mut r, write)?;
    read_settings(world, &mut r, write)?;
    let waiting = read_paths(world, &mut r, write)?;
    read_long_paths(world, &mut r, (write, version))?;
    read_flights(world, &mut r, (write, version))?;
    read_awaited(world, &mut r, (write, version))?;
    read_area_sources(world, &mut r, (write, version))?;
    read_contact_heights(world, &mut r, (write, version))?;
    read_older_marks(world, &mut r, (write, version))?;
    read_standing_points(world, &mut r, (write, version))?;
    read_contact_points(world, &mut r, (write, version))?;
    read_copied_units(world, &mut r, (write, version))?;
    read_keepers(world, &mut r, (write, version))?;
    read_farm_sways(world, &mut r, (write, version))?;
    read_builders_kept(world, &mut r, (write, version))?;
    read_farm_grounds(world, &mut r, (write, version))?;
    read_dead_awaited(world, &mut r, (write, version))?;
    read_air_places(world, &mut r, (write, version))?;
    // Only now: a search asked for again may lay a path longer than its unit's own waypoints,
    // whose rest goes in the table just read, and drops what the unit had there.
    if write {
        world.reissue_paths(waiting);
    }
    read_wonder_powers(world, &mut r, write)?;
    read_events(world, &mut r, write)?;
    let mut failed = false;
    let teams = crate::teams::Teams::from_words(&mut || match r.u32() {
        Ok(word) => Some(word),
        Err(_) => {
            failed = true;
            None
        }
    });
    let teams = teams.ok_or(if failed { LoadError::Truncated } else { LoadError::Malformed })?;
    if write {
        world.teams = teams;
    }
    read_sites(world, &mut r, write)?;
    read_trigger_marks(world, &mut r, write)?;
    read_herds(world, &mut r, write)?;
    read_environment(world, &mut r, write)?;
    read_players_in_use(world, &mut r, write)?;
    read_ai_variables(world, &mut r, write).and_then(|()| read_formations(world, &mut r, write))?;
    read_town_lists(world, &mut r, write).and_then(|()| read_timer(world, &mut r, write))?;
    read_player_records(world, &mut r, (write, version))?;
    read_fog_images(world, &mut r, (write, version))?;
    read_air_loaded(world, &mut r, (write, version))?;
    read_bodies(world, &mut r, (write, version))?;
    read_loaded_groups(world, &mut r, (write, version))?;
    read_stamps(world, &mut r, (write, version))?;
    read_population_apart(world, &mut r, (write, version))?;
    if r.at != bytes.len() {
        return Err(LoadError::Trailing);
    }
    if write && version < crate::computer::tasks::AREAS_VERSION {
        world.count_older_stands();
    }
    if write && version < TOWN_GROUPS_VERSION {
        world.name_older_groups();
    }
    assert_eq!(r.at, bytes.len());
    assert!(!write || world.unit_count == count);
    Ok(())
}

/// Drops what messages run since the last physics tick left waiting for the next one's end
/// (`crate::communications`): a save is taken with none (`World::units_waiting`), so a world
/// that had some when it was loaded over must not bring them into the loaded game.
fn forget_phase(world: &mut World<'_>) {
    world.commanded = false;
    *world.added = crate::active::Added::EMPTY;
    world.unit_swaps.clear();
    world.clicks = crate::clicked_point::NONE;
    world.land_found = crate::computer::land_route::Found::EMPTY;
    world.leaving.clear();
    world.leaving.name();
    // What the players answered or left is the other game's; their kit is lent again.
    (world.unanswered, world.swept_taken, world.answer_kit) = (u32::MAX, u32::MAX, None);
    assert!(world.unit_swaps.pairs().is_empty(), "no swap waits");
    assert_eq!(world.added.count, 0, "no unit waits");
}

/// The players' civilization codes and bought flags (version 215,
/// `crate::civilization_purchase`).
fn read_civilizations(
    world: &mut World<'_>,
    r: &mut Reader<'_>,
    write: bool,
) -> Result<(), LoadError> {
    let bought = r.u32()?;
    let mut codes = [[0u16; crate::civilization::POWERS_MAX]; PLAYER_COUNT_MAX];
    let mut counts = [0usize; PLAYER_COUNT_MAX];
    for (list, count) in codes.iter_mut().zip(&mut counts) {
        *count = usize::from(r.take::<1>()?[0]);
        if *count > list.len() {
            return Err(LoadError::Malformed);
        }
        for code in &mut list[..*count] {
            *code = u16::from_le_bytes(r.take()?);
        }
    }
    let lists: [&[u16]; PLAYER_COUNT_MAX] = core::array::from_fn(|at| &codes[at][..counts[at]]);
    let restored = world.civilizations.restored(bought, &lists).ok_or(LoadError::Malformed)?;
    if write {
        world.civilizations = restored;
    }
    assert!(counts.iter().all(|c| *c <= crate::civilization::POWERS_MAX), "bounded lists");
    assert!(r.at <= r.bytes.len(), "read inside the save");
    Ok(())
}

/// The civilization timer's flags (version 198, `crate::civilization_timer`), then the players'
/// civilizations.
fn read_timer(world: &mut World<'_>, r: &mut Reader<'_>, write: bool) -> Result<(), LoadError> {
    let flags = r.take::<1>()?[0];
    let timer = world.civilization_timer.with_flags(flags).ok_or(LoadError::Malformed)?;
    if write {
        world.civilization_timer = timer;
    }
    // The players' civilizations follow (version 215).
    read_civilizations(world, r, write)?;
    assert_eq!(timer.flags(), flags, "the flags as saved");
    assert!(r.at <= r.bytes.len(), "read inside the save");
    Ok(())
}

/// Every player's towns as `TownLists::words` wrote them (version 183, `crate::town_list`).
fn read_town_lists(
    world: &mut World<'_>,
    r: &mut Reader<'_>,
    write: bool,
) -> Result<(), LoadError> {
    let before = r.at;
    let mut truncated = false;
    let mut next = || match r.u32() {
        Ok(word) => Some(word),
        Err(_) => {
            truncated = true;
            None
        }
    };
    let into = if write { Some(&mut *world.town_lists) } else { None };
    if !crate::town_list::TownLists::read(&mut next, into) {
        return Err(if truncated { LoadError::Truncated } else { LoadError::Malformed });
    }
    assert!(r.at > before, "the switch at least");
    assert!(r.at <= r.bytes.len(), "read inside the save");
    Ok(())
}

/// The computer players' task lists (`crate::computer::tasks`), each its count and its tasks;
/// `named` when the save names their places' records, from
/// [`crate::computer::tasks::AREAS_VERSION`]. They go straight into the world's one room, which is
/// too large for a copy on the stack.
fn read_tasks(
    world: &mut World<'_>,
    r: &mut Reader<'_>,
    write: bool,
    named: bool,
) -> Result<(), LoadError> {
    use crate::computer::tasks::{TASKS_MAX, Task};
    let rectangles = world.rectangle_areas().count();
    let mut total = 0usize;
    if write {
        world.tasks.reset();
    }
    for player in 1..PLAYER_COUNT_MAX {
        let player = u8::try_from(player).expect("a player slot");
        let count = crate::map::index(r.u32()?);
        if count > TASKS_MAX - total {
            return Err(LoadError::Malformed);
        }
        total += count;
        for _ in 0..count {
            let mut truncated = false;
            let mut next = || {
                let word = r.u32().ok();
                truncated |= word.is_none();
                word
            };
            let area_of = |(x, y): (u16, u16)| world.record_at((i32::from(x), i32::from(y)));
            let older: Option<&dyn Fn((u16, u16)) -> u16> =
                if named { None } else { Some(&area_of) };
            let task = Task::read(&mut next, older).filter(|t| t.rectangle() <= rectangles);
            let refused = if truncated { LoadError::Truncated } else { LoadError::Malformed };
            let task = task.ok_or(refused)?;
            let pushed = !write || world.tasks.push(player, task);
            assert!(pushed, "within the room checked");
        }
    }
    assert!(total <= TASKS_MAX, "bounded");
    assert!(!write || world.tasks.of(0).is_empty(), "the world has no tasks");
    Ok(())
}

/// What Set AI Variable effects left (`crate::computer::variables`) and the groups scenario
/// effects posted (`crate::computer::scenario_ai`), version 132, and the combat managers' task
/// lists (`crate::computer::tasks`), version 138, and the wonder watch
/// (`crate::computer::wonder_response`), version 141.
fn read_ai_variables(
    world: &mut World<'_>,
    r: &mut Reader<'_>,
    write: bool,
) -> Result<(), LoadError> {
    let before = r.at;
    let mut truncated = false;
    let variables = crate::computer::variables::Variables::read(&mut || match r.u32() {
        Ok(word) => Some(word),
        Err(_) => {
            truncated = true;
            None
        }
    });
    let variables =
        variables.ok_or(if truncated { LoadError::Truncated } else { LoadError::Malformed })?;
    assert!(!variables.any() || variables != crate::computer::variables::Variables::EMPTY);
    let named = r.version() >= crate::computer::tasks::AREAS_VERSION;
    let mut next = || match r.u32() {
        Ok(word) => Some(word),
        Err(_) => {
            truncated = true;
            None
        }
    };
    let orders = crate::computer::scenario_ai::Orders::read(&mut next, !named);
    let orders =
        orders.ok_or(if truncated { LoadError::Truncated } else { LoadError::Malformed })?;
    // In the place of the world's count of tasks, which has none.
    let base = r.u32()?;
    if !named && base != 0 {
        return Err(LoadError::Malformed);
    }
    read_tasks(world, r, write, named)?;
    let watch = crate::computer::wonder_response::Watch::read(&mut || match r.u32() {
        Ok(word) => Some(word),
        Err(_) => {
            truncated = true;
            None
        }
    });
    let watch = watch.ok_or(if truncated { LoadError::Truncated } else { LoadError::Malformed })?;
    // Straight to the world on the writing pass: too large for the stack.
    let kept = write.then_some(&mut world.combat.hits);
    let mut next = || match r.u32() {
        Ok(word) => Some(word),
        Err(_) => {
            truncated = true;
            None
        }
    };
    let hits = crate::computer::respond::Hits::read(&mut next, kept);
    hits.ok_or(if truncated { LoadError::Truncated } else { LoadError::Malformed })?;
    assert!(!truncated, "every list read whole");
    assert_eq!((r.at - before) % 4, 0, "whole words");
    let rectangles = world.rectangle_areas().count();
    if orders.rectangle_most() > rectangles {
        return Err(LoadError::Malformed);
    }
    if write {
        world.rectangle_base = base;
        world.ai_variables = variables;
        world.scenario_orders = orders;
        world.combat.wonders = watch;
    }
    Ok(())
}

/// The environment manager's words (`crate::environment`).
fn read_environment(
    world: &mut World<'_>,
    r: &mut Reader<'_>,
    write: bool,
) -> Result<(), LoadError> {
    let before = r.at;
    let mut words = [0u32; 7];
    for word in &mut words {
        *word = r.u32()?;
    }
    assert_eq!(r.at - before, 28, "seven words");
    let environment =
        crate::environment::Environment::from_words(words).ok_or(LoadError::Malformed)?;
    assert_eq!(environment.words(), words, "the words as read");
    if write {
        world.environment = environment;
    }
    Ok(())
}

/// The active list's two stamps, then every unit, each with its stamp; the patrol groups and
/// the list's links go in once all are read. Returns the count and the last stamp given.
fn read_units(
    world: &mut World<'_>,
    r: &mut Reader<'_>,
    (write, groups): (bool, &crate::patrol::Table),
) -> Result<(u32, u32), LoadError> {
    let (activations, joined, listings) = (r.u32()?, r.u32()?, r.u32()?);
    let regions = r.u32()?;
    let count = r.u32()?;
    if write {
        world.make_room_for_units(count);
    }
    if crate::map::index(count) > world.units_most() || joined > activations {
        return Err(LoadError::Malformed);
    }
    if write {
        let slots = world.hot.len();
        world.contacts.free = crate::contacts::clear(world.contacts.nodes, slots);
        world.contacts.listings = listings;
        world.contacts.regions = regions;
        // Every queue is forgotten; the loaded units take theirs afresh below, in unit order.
        world.queues.clear();
        world.goal_queues.clear();
        world.far_waypoints.clear();
        world.air_queues = crate::air_queues::AirQueues::EMPTY;
        for unit in world.units.iter_mut() {
            (unit.queue_at, unit.queue_length) = (0, 0);
            unit.queued = crate::goal_queues::Queued::default();
        }
    }
    let (mut queued, mut goals_held, mut far_held, mut places) = (0usize, 0usize, 0usize, 0usize);
    // Contacts take nodes past the heads; a save holding more than the pool is refused.
    let free = u32::try_from(world.contacts.nodes.len() - world.hot.len()).expect("bounded");
    let mut nodes = 0u32;
    let mut stamps = [0u32; crate::air_queues::PLACES_MAX];
    #[allow(clippy::large_stack_arrays, reason = "one queue's, for the whole load")]
    let mut room = GoalRoom {
        goals: [Goal::default(); crate::goal_queues::QUEUED_MAX],
        spots: [None; crate::goal_queues::QUEUED_MAX],
    };
    for index in 0..count {
        let (loaded, (items, length), waiting) =
            read_unit(r, world.rules.classes.len(), &mut room)?;
        let place = r.queued.take();
        places += usize::from(place.is_some());
        let far = r.far.take();
        far_held += far.map_or(0, |(_, many)| many);
        r.checks().unit(index, loaded.owner, loaded.deleted);
        let (goals, spots) = (&room.goals[..waiting], &room.spots[..waiting]);
        queued += usize::from(length);
        goals_held += goals.len();
        let too_many = far_held > crate::far_waypoints::HELD_MAX;
        if queued > crate::queues::ITEMS_MAX
            || goals_held > crate::goal_queues::GOALS_MAX
            || places > crate::air_queues::PLACES_MAX
            || too_many
        {
            return Err(LoadError::Malformed);
        }
        let on_list =
            loaded.activation <= activations && (loaded.activation != 0 || !loaded.leaving);
        let known = patrols_known(&loaded, goals, (groups, world.map().side()));
        // `read_unit` has checked its class.
        let class = &world.rules.classes[usize::from(loaded.class)];
        let sound = loaded.sound_health(crate::units::is_building(class));
        if !known || !on_list || !sound {
            return Err(LoadError::Malformed);
        }
        if write {
            world.units[crate::map::index(index)] = loaded;
            world.queue_restore(index, &items[..usize::from(length)]);
            world.goals_restore(index, goals, spots);
            if let Some(far) = far {
                read_far(world, index, r.bytes, far)?;
            }
        }
        if let Some(((queue, stamp), airport)) = place.zip(loaded.airport).filter(|_| write) {
            queue_by_stamp(world, &mut stamps, (airport, loaded.id, queue), stamp);
        }
        let (listed, length) = read_contacts(world, r, (index, count, (listings, regions)), write)?;
        nodes = nodes.saturating_add(length);
        if nodes > free {
            return Err(LoadError::Malformed);
        }
        if write {
            world.units[crate::map::index(index)].listed = listed;
        }
    }
    if write {
        // Units the running game made since the save leave their slots empty, as in a world the save
        // loads into fresh.
        let made = crate::map::index(world.unit_count.max(count));
        world.units[crate::map::index(count)..made].fill(Unit::default());
        world.unit_count = count;
        // A save of an older build may hold goals of deleted units, which are nobody's.
        for index in 0..count {
            if world.units[crate::map::index(index)].deleted {
                world.deleted_goals_go(index);
            }
        }
        world.patrols.table = *groups;
        (world.activations, world.joined) = (activations, joined);
        world.rebuild_lookups();
        world.relink();
        world.rebuild_places();
        assert!(world.list_holds(), "the list rebuilt from the stamps");
    }
    assert!(joined <= activations, "checked above");
    assert!(!write || world.unit_count == count, "every unit read in");
    Ok((count, activations))
}

/// An airplane's place as a save before version 305 keeps it, put among those read so far
/// by its stamp; `stamps` are theirs.
fn queue_by_stamp(
    world: &mut World<'_>,
    stamps: &mut [u32; crate::air_queues::PLACES_MAX],
    (airport, airplane, queue): (u32, u32, u8),
    stamp: u32,
) {
    let count = world.air_queues.all().len();
    let at = stamps[..count].iter().position(|s| *s > stamp).unwrap_or(count);
    let place = crate::air_queues::Place { airport, airplane, queue };
    if world.air_queues.insert(at, place) {
        stamps[at..=count].rotate_right(1);
        stamps[at] = stamp;
    }
    assert!(stamp != 0, "a queued airplane is stamped");
    assert!(stamps[..world.air_queues.all().len()].is_sorted(), "in the order they joined");
}

/// Every vertex height, row by row. Any finite height is taken, on either side of sea level: an
/// airport's runway levels wet vertices too (`crate::runway_ground`).
fn read_heights(world: &mut World<'_>, r: &mut Reader<'_>, write: bool) -> Result<(), LoadError> {
    let count = u32::try_from(world.map.heights().len()).expect("bounded");
    for at in 0..count {
        let height = r.f32()?;
        if !height.is_finite() {
            return Err(LoadError::Malformed);
        }
        if write {
            let restored = world.map.restore_height(at, height);
            assert!(restored, "checked above");
        }
    }
    assert!(count > 0, "a map has vertices");
    assert!(r.at >= crate::map::index(count) * 4, "four bytes a vertex");
    Ok(())
}

/// The tiles whose stored lowest corner (`RTSTile+0x10`) is not their corners' lowest, beside a
/// levelled footprint or runway (version 112): their count, then each tile's index and value; then
/// [`stale_water`]'s tiles, when there are any.
fn stale_lowest(w: &mut Writer<'_>, world: &World<'_>) {
    let side = world.map.side();
    let stale = |at: &u32| {
        let (x, y) = (at % side, at / side);
        world.map.lowest(x, y).to_bits() != world.map.corner_lowest(x, y).to_bits()
    };
    let count = (0..side * side).filter(stale).count();
    let before = w.at;
    let water = (0..side * side).any(|at| water_is_stale(world, at));
    let follows = if water { WATER_FOLLOWS } else { 0 };
    w.put(&(u32::try_from(count).expect("bounded") | follows).to_le_bytes());
    for at in (0..side * side).filter(stale) {
        w.put(&at.to_le_bytes());
        w.put(&world.map.lowest(at % side, at / side).to_bits().to_le_bytes());
    }
    assert!(count <= crate::map::index(side * side), "a tile at most once");
    assert_eq!(w.at - before, 4 + 8 * count, "the count, then each tile and height");
    if water {
        stale_water(w, world);
    }
}

/// Restores [`stale_lowest`]'s tiles after the heights have set every tile's from its corners.
fn read_stale_lowest(
    world: &mut World<'_>,
    r: &mut Reader<'_>,
    (write, version): (bool, u32),
) -> Result<(), LoadError> {
    let side = world.map.side();
    let word = r.u32()?;
    let water = version >= WATER_VERSION && word & WATER_FOLLOWS != 0;
    let count = if water { word & !WATER_FOLLOWS } else { word };
    if count > side * side {
        return Err(LoadError::Malformed);
    }
    for _ in 0..count {
        let (at, value) = (r.u32()?, r.f32()?);
        if at >= side * side || !value.is_finite() {
            return Err(LoadError::Malformed);
        }
        if write {
            assert!(world.map.set_lowest(at % side, at / side, value), "checked above");
        }
    }
    assert!(count <= side * side, "checked above");
    read_stale_water(world, r, (write, water))
}

/// The first version with the tiles whose water mark is not their lowest corner's.
const WATER_VERSION: u32 = 320;
/// The bit of [`stale_lowest`]'s count that says [`stale_water`]'s tiles follow it: past any
/// count of a map's tiles.
const WATER_FOLLOWS: u32 = 1 << 31;

/// Whether the terrain mesh marks tile `at` otherwise than its stored lowest corner says
/// ([`crate::map::Map::is_water`]), as those of a runway strip raised from the sea.
fn water_is_stale(world: &World<'_>, at: u32) -> bool {
    let (x, y) = (at % world.map.side(), at / world.map.side());
    world.map.is_water(x, y) != (world.map.lowest(x, y) < 0.0)
}

/// The tiles [`water_is_stale`] finds (version 320): their count, then each one's index. A tile
/// not listed is water when its lowest corner is below 0.
fn stale_water(w: &mut Writer<'_>, world: &World<'_>) {
    let tiles = world.map.side() * world.map.side();
    let count = (0..tiles).filter(|at| water_is_stale(world, *at)).count();
    let before = w.at;
    w.put(&u32::try_from(count).expect("bounded").to_le_bytes());
    for at in (0..tiles).filter(|at| water_is_stale(world, *at)) {
        w.put(&at.to_le_bytes());
    }
    assert!(count > 0, "written only when there are any");
    assert_eq!(w.at - before, 4 + 4 * count, "the count, then each tile");
}

/// Restores every tile's water mark, once its lowest corner is back: [`stale_water`]'s tiles
/// where they `follow`, and every other tile's from its lowest corner, one that this world was
/// built with otherwise too.
fn read_stale_water(
    world: &mut World<'_>,
    r: &mut Reader<'_>,
    (write, follow): (bool, bool),
) -> Result<(), LoadError> {
    let side = world.map.side();
    if write {
        for at in 0..side * side {
            let (x, y) = (at % side, at / side);
            let water = world.map.lowest(x, y) < 0.0;
            assert!(world.map.set_water(x, y, water), "a tile of the grid");
        }
    }
    let count = if follow { r.u32()? } else { 0 };
    if count > side * side || follow && count == 0 {
        return Err(LoadError::Malformed);
    }
    let mut last = None;
    for _ in 0..count {
        let at = r.u32()?;
        if at >= side * side || last.is_some_and(|last| at <= last) {
            return Err(LoadError::Malformed);
        }
        last = Some(at);
        if write {
            let (x, y) = (at % side, at / side);
            let water = world.map.is_water(x, y);
            assert!(world.map.set_water(x, y, !water), "checked above");
        }
    }
    assert!(count <= side * side, "checked above");
    Ok(())
}

/// The live patrol groups: their count, then each one's slot, owner, loop flag and points.
fn patrols(w: &mut Writer<'_>, world: &World<'_>) {
    let live = world.patrols.iter().filter(|g| g.live).count();
    w.put(&u32::try_from(live).expect("bounded").to_le_bytes());
    for (slot, group, points) in world.patrols.live() {
        let flags = u8::from(group.closed) | u8::from(group.town) << 1;
        w.put(&[slot, group.owner, flags]);
        w.put(&group.count.to_le_bytes());
        // Each point's id follows its tile (version 163).
        for point in points {
            w.put(&point.tile.0.to_le_bytes());
            w.put(&point.tile.1.to_le_bytes());
            w.put(&point.id.to_le_bytes());
            w.put(&point.height.to_le_bytes());
            w.put(&point.listed.to_le_bytes());
            // The idle it was made in (version 345); a town's points say theirs in the table.
            if !group.town {
                w.put(&[point.idle.animation]);
                w.put(&point.idle.hold.to_le_bytes());
            }
            w.put(&[u8::from(point.killed)]);
        }
        // Which town's group it is (version 333).
        w.put(&group.town_group.to_le_bytes());
    }
    assert!(live <= crate::patrol::GROUPS_MAX, "a bounded table");
    assert!(world.patrols.iter().all(|g| g.live || g.count == 0), "free slots are empty");
    // The towns' points follow the groups (version 87), then the released groups' points'
    // terms (version 118).
    town_points(w, world);
    w.put(&world.patrols.retired_term.to_le_bytes());
}

/// The herds (`crate::herds`), version 88: the count and the last id, then each herd's words;
/// then (version 89) the animals waiting to join one (`crate::births`), a count and four words
/// each.
fn herds(w: &mut Writer<'_>, world: &World<'_>) {
    let herds = world.herds();
    w.put(&herds.count.to_le_bytes());
    w.put(&herds.last_id.to_le_bytes());
    for herd in herds.all() {
        herd.words(&mut |word| w.put(&word.to_le_bytes()));
    }
    w.put(&u32::from(herds.pending_count).to_le_bytes());
    for waiting in herds.pending() {
        waiting.words(&mut |word| w.put(&word.to_le_bytes()));
    }
    assert!(usize::from(herds.count) <= crate::herds::HERDS_MAX, "a bounded table");
    assert_eq!(herds.all().len(), usize::from(herds.count));
}

/// Each player's tech nodes' bits (version 119, `crate::tech_nodes`): the count of words not
/// zero, then each as its place among the planes' words and the word. Most are zero.
fn tech_nodes(w: &mut Writer<'_>, world: &World<'_>) {
    for nodes in world.tech_nodes.iter() {
        let count = nodes.words().filter(|word| *word != 0).count();
        w.put(&u32::try_from(count).expect("bounded by the planes").to_le_bytes());
        for (at, word) in nodes.words().enumerate().filter(|(_, word)| *word != 0) {
            w.put(&u16::try_from(at).expect("bounded by the planes").to_le_bytes());
            w.put(&word.to_le_bytes());
        }
        assert!(count <= crate::tech_nodes::TechNodes::WORDS, "a word a place at most");
    }
    assert!(crate::tech_nodes::TechNodes::WORDS <= usize::from(u16::MAX), "places fit");
}

/// The tech nodes' bits as `tech_nodes` wrote them: places in order, inside the planes.
fn read_tech_nodes(
    world: &mut World<'_>,
    r: &mut Reader<'_>,
    write: bool,
) -> Result<(), LoadError> {
    for player in 0..PLAYER_COUNT_MAX {
        let before = r.at;
        let count = usize::try_from(r.u32()?).map_err(|_| LoadError::Malformed)?;
        if count > crate::tech_nodes::TechNodes::WORDS {
            return Err(LoadError::Malformed);
        }
        let mut words = [0u64; crate::tech_nodes::TechNodes::WORDS];
        let mut next = 0usize;
        for _ in 0..count {
            let at = usize::from(u16::from_le_bytes(r.take()?));
            let word = u64::from_le_bytes(r.take()?);
            if at < next || at >= words.len() || word == 0 {
                return Err(LoadError::Malformed);
            }
            words[at] = word;
            next = at + 1;
        }
        assert_eq!(r.at - before, 4 + 10 * count, "the count, then an index and a word each");
        if write {
            world.tech_nodes[player] = crate::tech_nodes::TechNodes::from_words(&words);
        }
    }
    assert!(r.at <= r.bytes.len(), "read inside the save");
    Ok(())
}

/// The herds as `herds` wrote them, each of a player in the game, as many as the world has room
/// for.
fn read_herds(world: &mut World<'_>, r: &mut Reader<'_>, write: bool) -> Result<(), LoadError> {
    let count = u16::from_le_bytes(r.take()?);
    let last_id = u16::from_le_bytes(r.take()?);
    if usize::from(count) > world.herds.room() {
        return Err(LoadError::Malformed);
    }
    for at in 0..usize::from(count) {
        let mut fixed = [0u32; crate::herds::HERD_WORDS];
        for word in &mut fixed {
            *word = r.u32()?;
        }
        let mut failed = false;
        let mut next = || match r.u32() {
            Ok(word) => Some(word),
            Err(_) => {
                failed = true;
                None
            }
        };
        let herd = crate::herds::Herd::from_words(&fixed, &mut next);
        let Some(herd) = herd.filter(|h| usize::from(h.owner) < PLAYER_COUNT_MAX) else {
            return Err(if failed { LoadError::Truncated } else { LoadError::Malformed });
        };
        if write {
            world.herds.herds[at] = herd;
        }
    }
    if write {
        world.herds.herds[usize::from(count)..].fill(crate::herds::Herd::EMPTY);
        (world.herds.count, world.herds.last_id) = (count, last_id);
    }
    let waiting = r.u32()?;
    let waiting = usize::try_from(waiting).map_err(|_| LoadError::Malformed)?;
    if waiting > crate::herds::PENDING_MAX {
        return Err(LoadError::Malformed);
    }
    for at in 0..waiting {
        let words = [r.u32()?, r.u32()?, r.u32()?, r.u32()?];
        let joining = crate::herds::Joining::from_words(words).ok_or(LoadError::Malformed)?;
        if write {
            world.herds.pending[at] = joining;
        }
    }
    if write {
        world.herds.pending_count = u16::try_from(waiting).expect("checked above");
    }
    assert!(usize::from(count) <= crate::herds::HERDS_MAX, "a bounded table");
    assert!(r.at <= r.bytes.len(), "read inside the save");
    Ok(())
}

/// What stands for a count of town points in its byte when they are this many or more: the count
/// itself follows, as a `u16`. Saves from before such counts were kept never hold it.
const TOWN_POINTS_MANY: u8 = u8::MAX;

/// The towns' patrol points the start made (`crate::start`), version 87.
fn town_points(w: &mut Writer<'_>, world: &World<'_>) {
    let points = world.town_points();
    match u8::try_from(points.len()) {
        Ok(count) if count < TOWN_POINTS_MANY => w.put(&[count]),
        _ => {
            w.put(&[TOWN_POINTS_MANY]);
            w.put(&u16::try_from(points.len()).expect("bounded").to_le_bytes());
        }
    }
    for point in points {
        w.put(&[point.owner, point.animation]);
        w.put(&point.tile.0.to_le_bytes());
        w.put(&point.tile.1.to_le_bytes());
        w.put(&point.carried_milliseconds.to_le_bytes());
        // Its id and whether it was killed (version 163), and whether it waits for its place on
        // the world's list (bit 1, version 290), and is a stray (bit 2, version 291).
        w.put(&point.id.to_le_bytes());
        w.put(&[point.flags()]);
        w.put(&point.height.to_le_bytes());
        w.put(&point.listed.to_le_bytes());
        w.put(&point.group.to_le_bytes());
    }
    assert!(points.len() <= crate::start::TOWN_POINTS_MAX, "a bounded table");
    assert!(points.iter().all(|p| p.animation == 7 || p.animation == 8), "an idle animation");
}

/// The height a patrol point on `tile` was made at (version 294), as its bits; the ground's
/// there now in an older save, whose map is read before its points.
fn read_point_height(
    world: &World<'_>,
    r: &mut Reader<'_>,
    (tile, version): ((u16, u16), u32),
) -> Result<u32, LoadError> {
    assert!(version <= VERSION, "a known version");
    if version < 294 {
        return Ok(world.path_point_height(tile));
    }
    let bits = r.u32()?;
    if !f32::from_bits(bits).is_finite() {
        return Err(LoadError::Malformed);
    }
    assert!(r.at <= r.bytes.len(), "read inside the save");
    Ok(bits)
}

/// The towns' patrol points as `town_points` wrote them: owners in the game, tiles on the map;
/// then the retired goals' term (`crate::patrol`).
#[allow(clippy::large_stack_arrays, reason = "one load's, no allocation")]
fn read_town_points(
    world: &mut World<'_>,
    r: &mut Reader<'_>,
    (write, version): (bool, u32),
) -> Result<(), LoadError> {
    let [few] = r.take::<1>()?;
    let count =
        if few == TOWN_POINTS_MANY { u16::from_le_bytes(r.take()?) } else { u16::from(few) };
    if usize::from(count) > crate::start::TOWN_POINTS_MAX {
        return Err(LoadError::Malformed);
    }
    let mut points = [crate::start::TownPoint::default(); crate::start::TOWN_POINTS_MAX];
    for point in points.iter_mut().take(usize::from(count)) {
        let [owner, animation] = r.take::<2>()?;
        let tile = (u16::from_le_bytes(r.take()?), u16::from_le_bytes(r.take()?));
        let carried_milliseconds = r.u32()?;
        let id = r.u32()?;
        let [flags] = r.take::<1>()?;
        let side = world.map.side();
        let on_map = u32::from(tile.0) < side && u32::from(tile.1) < side;
        if usize::from(owner) >= PLAYER_COUNT_MAX || !(animation == 7 || animation == 8) || !on_map
        {
            return Err(LoadError::Malformed);
        }
        if flags > 7 {
            return Err(LoadError::Malformed);
        }
        let (killed, waiting) = (flags & 1 != 0, flags & 2 != 0);
        let stray = flags & 4 != 0;
        let height = read_point_height(world, r, (tile, version))?;
        let listed = if version < 303 { 0 } else { r.u32()? };
        *point = crate::start::TownPoint {
            owner,
            tile,
            animation,
            carried_milliseconds,
            id,
            killed,
            waiting,
            stray,
            height,
            listed,
            // Read after the world's list ([`read_point_places`]).
            list_place: 0,
            group: if version < TOWN_GROUPS_VERSION { 0 } else { r.u32()? },
        };
    }
    r.checks().town_points = count;
    let retired_term = r.u32()?;
    if write {
        world.patrols.town = crate::start::TownPoints { points, count };
        world.patrols.retired_term = retired_term;
    }
    assert!(usize::from(count) <= crate::start::TOWN_POINTS_MAX, "a bounded table");
    assert!(r.at <= r.bytes.len(), "read inside the save");
    Ok(())
}

/// The idle a patrol point was made in, as `patrols` wrote it.
fn read_point_idle(r: &mut Reader<'_>) -> Result<crate::reserved_ids::MadeIdle, LoadError> {
    let [animation] = r.take::<1>()?;
    let hold = r.u32()?;
    if !matches!(animation, 7 | 8) {
        return Err(LoadError::Malformed);
    }
    assert!(r.at <= r.bytes.len(), "read inside the save");
    assert!(animation == 7 || animation == 8, "one of the idle pair");
    Ok(crate::reserved_ids::MadeIdle { animation, hold })
}

/// The patrol groups as `patrols` wrote them in a save of `version`, in slot order, each with a
/// known owner and its points on the map.
#[allow(clippy::large_stack_arrays, reason = "one load's copy of the groups")]
fn read_patrols(
    world: &World<'_>,
    r: &mut Reader<'_>,
    version: u32,
) -> Result<crate::patrol::Table, LoadError> {
    let mut table = crate::patrol::Table::EMPTY;
    let live = crate::map::index(r.u32()?);
    if live > crate::patrol::GROUPS_MAX {
        return Err(LoadError::Malformed);
    }
    let (mut last, mut total) = (None, 0usize);
    for _ in 0..live {
        // The flags: bit 0 the closed loop, bit 1 a town's group (version 152).
        let [slot, owner, flags] = r.take::<3>()?;
        let older = version < LONG_PATROLS_VERSION;
        let count = if older { u16::from(r.take::<1>()?[0]) } else { r.u16()? };
        let ordered = last.is_none_or(|l| slot > l);
        // Only a town's group can have lost every point, and only since version 323.
        let least = u16::from(flags >> 1 != 1 || version < 323);
        total += usize::from(count);
        let count_fits = count >= least && (!older || count <= OLDER_PATROL_POINTS);
        let fits = usize::from(slot) < crate::patrol::GROUPS_MAX && ordered && count_fits;
        let room = total <= crate::patrol::POINTS_MAX;
        if !fits || !room || usize::from(owner) >= PLAYER_COUNT_MAX || flags > 3 {
            return Err(LoadError::Malformed);
        }
        let (closed, town) = (flags & 1 == 1, flags >> 1 == 1);
        let empty = crate::patrol::Group::EMPTY;
        table[usize::from(slot)] =
            crate::patrol::Group { owner, closed, live: true, town, ..empty };
        for at in 0..count {
            let point = read_patrol_point(world, r, (version, town))?;
            table.insert(slot, at, point.tile);
            table.points_mut(slot)[usize::from(at)] = point;
        }
        if older {
            read_killed_bits(r, version, table.points_mut(slot))?;
        }
        table[usize::from(slot)].town_group =
            if version < TOWN_GROUPS_VERSION { 0 } else { r.u32()? };
        last = Some(slot);
    }
    assert!(table.iter().filter(|g| g.live).count() == live, "every saved group");
    assert!(r.at <= r.bytes.len(), "read inside the save");
    Ok(table)
}

/// One point of a patrol group, a town's or not, as [`patrols`] wrote it in a save of `version`.
fn read_patrol_point(
    world: &World<'_>,
    r: &mut Reader<'_>,
    (version, town): (u32, bool),
) -> Result<crate::patrol::Point, LoadError> {
    let (tile, id) = ((r.u16()?, r.u16()?), r.u32()?);
    if u32::from(tile.0) >= world.map.side() || u32::from(tile.1) >= world.map.side() {
        return Err(LoadError::Malformed);
    }
    let height = read_point_height(world, r, (tile, version))?;
    let listed = if version < 303 { 0 } else { r.u32()? };
    let mut point = crate::patrol::Point { tile, id, height, listed, ..crate::patrol::Point::FREE };
    if version >= POINT_IDLES_VERSION && !town {
        point.idle = read_point_idle(r)?;
    }
    if version >= LONG_PATROLS_VERSION {
        point.killed = match r.take::<1>()? {
            [0] => false,
            [1] => true,
            _ => return Err(LoadError::Malformed),
        };
    }
    assert!(r.at <= r.bytes.len(), "read inside the save");
    assert!(u32::from(tile.0.max(tile.1)) < world.map.side(), "on the map");
    Ok(point)
}

/// Which of a group's `points` were killed, a bit each after them before version 347: sixteen
/// bits before version 280, then 64.
fn read_killed_bits(
    r: &mut Reader<'_>,
    version: u32,
    points: &mut [crate::patrol::Point],
) -> Result<(), LoadError> {
    assert!(points.len() <= usize::from(OLDER_PATROL_POINTS), "a bit each");
    let killed = if version < 280 { u64::from(r.u16()?) } else { u64::from_le_bytes(r.take()?) };
    let count = u32::try_from(points.len()).expect("at most 64");
    if killed.checked_shr(count).unwrap_or(0) != 0 {
        return Err(LoadError::Malformed);
    }
    for (at, point) in points.iter_mut().enumerate() {
        point.killed = killed >> at & 1 == 1;
    }
    let read = points.iter().filter(|point| point.killed).count();
    assert_eq!(read, killed.count_ones() as usize, "every bit a point's");
    Ok(())
}

/// The tiles the explore goals have tried (version 223, `crate::explore_tried`): the next
/// goal's number, how many blocks of tiles, then each its key and its rows, a bit a tile. A
/// save before version 347 counts the tiles, a word each.
fn explorations(w: &mut Writer<'_>, world: &World<'_>) {
    let before = w.at;
    let (next, count) = world.explore_tried.counters();
    w.put(&next.to_le_bytes());
    w.put(&count.to_le_bytes());
    for (key, rows) in world.explore_tried.blocks() {
        w.put(&key.to_le_bytes());
        rows.iter().for_each(|row| w.put(&row.to_le_bytes()));
    }
    let block = 4 + 4 * crate::explore_tried::BLOCK_WORDS;
    assert_eq!(w.at - before, 6 + block * crate::map::index(count), "every block");
    assert!(next != 0, "numbers from 1");
}

/// The tiles [`explorations`] wrote.
fn read_explorations(
    world: &mut World<'_>,
    r: &mut Reader<'_>,
    write: bool,
) -> Result<(), LoadError> {
    let (next, count) = (u16::from_le_bytes(r.take()?), r.u32()?);
    let room = world.explore_tried.room();
    if !crate::explore_tried::Tried::numbers(next) || crate::map::index(count) > room {
        return Err(LoadError::Malformed);
    }
    if write {
        world.explore_tried.reset();
        world.explore_tried.set_next(next);
    }
    let older = r.version() < TRIED_BLOCKS_VERSION;
    for _ in 0..count {
        let key = r.u32()?;
        let sound = if older {
            key >> 18 != 0 && (!write || world.explore_tried.load_older(key))
        } else {
            let mut rows = [0u32; crate::explore_tried::BLOCK_WORDS];
            for row in &mut rows {
                *row = r.u32()?;
            }
            crate::explore_tried::sound(key, &rows)
                && (!write || world.explore_tried.load(key, &rows))
        };
        if !sound {
            return Err(LoadError::Malformed);
        }
    }
    assert!(!write || world.explore_tried.counters().1 <= count, "each block once");
    assert!(r.at <= r.bytes.len(), "read inside the save");
    Ok(())
}

/// The waypoints units have past their own (version 267, `crate::unit_paths`): how many
/// units, then each one's id, whether its path is cut, how many points, and each point with
/// its length.
fn long_paths(w: &mut Writer<'_>, world: &World<'_>) {
    let before = w.at;
    let count = u32::try_from(world.long_paths().count()).expect("bounded by the units");
    w.put(&count.to_le_bytes());
    for (unit, points) in world.long_paths() {
        w.put(&unit.id.to_le_bytes());
        w.put(&[u8::from(unit.path_cut)]);
        w.put(&u16::try_from(points.len()).expect("a bounded path").to_le_bytes());
        for waypoint in points {
            let [x, y, z] = waypoint.point;
            [x, y, z, waypoint.length].iter().for_each(|f| w.put(&f.to_bits().to_le_bytes()));
        }
    }
    assert!(w.at >= before + 4 + 7 * crate::map::index(count), "every path written");
    assert!(count <= world.unit_count, "a path a unit");
}

/// The paths [`long_paths`] wrote. A save of version 266 has none: its units kept 16 waypoints
/// and planned again at the end of a path that filled them.
fn read_long_paths(
    world: &mut World<'_>,
    r: &mut Reader<'_>,
    (write, version): (bool, u32),
) -> Result<(), LoadError> {
    if write {
        world.unit_paths.clear();
    }
    if version < 267 {
        let count = if write { crate::map::index(world.unit_count) } else { 0 };
        for unit in &mut world.units[..count] {
            unit.path_cut = usize::from(unit.waypoint_count) == WAYPOINTS_MAX;
        }
        return Ok(());
    }
    let (mut paths, mut held) = (0usize, 0usize);
    for _ in 0..r.u32()? {
        let (id, cut) = (r.u32()?, r.bool()?);
        let count = usize::from(u16::from_le_bytes(r.take()?));
        (paths, held) = (paths + usize::from(count > 0), held + count);
        if paths > crate::unit_paths::PATHS_MAX || held > crate::unit_paths::POINTS_MAX {
            return Err(LoadError::Malformed);
        }
        #[allow(clippy::large_stack_arrays, reason = "one path's, 32 KB at most")]
        let mut points = [crate::unit_paths::Waypoint::default(); crate::paths::PATH_TILES];
        let points = points.get_mut(..count).ok_or(LoadError::Malformed)?;
        for waypoint in points.iter_mut() {
            let (x, y, z, length) = (r.f32()?, r.f32()?, r.f32()?, r.f32()?);
            // A flier's lie off the map too.
            let known = [x, y].iter().all(|at| at.abs() < POINT_MAX) && z.is_finite();
            if !known || !length.is_finite() || length < 0.0 {
                return Err(LoadError::Malformed);
            }
            *waypoint = crate::unit_paths::Waypoint { point: [x, y, z], length };
        }
        if !write {
            continue;
        }
        // A unit the save does not hold, or one with no path of its own, keeps none.
        let Some(index) = world.index_of(id) else { continue };
        let unit = world.unit_mut(index);
        (unit.waypoints_beyond, unit.path_cut) = (0, cut);
        if count > 0 && unit.waypoints_left() > 0 {
            world.keep_beyond(index, points);
        }
    }
    assert!(r.at <= r.bytes.len(), "read inside the save");
    Ok(())
}

/// The fliers' own waypoints as points (version 269, `crate::flight_path`): how many fliers
/// keep one (used up or not), then each one's id and its points, one for each waypoint it was
/// laid.
fn flights(w: &mut Writer<'_>, world: &World<'_>) {
    let before = w.at;
    let units = &world.units[..crate::map::index(world.unit_count)];
    let fliers = || units.iter().filter(|u| u.exact);
    let count = u32::try_from(fliers().count()).expect("bounded by the units");
    w.put(&count.to_le_bytes());
    for flier in fliers() {
        w.put(&flier.id.to_le_bytes());
        w.put(&[flier.waypoint_count]);
        for (x, y) in &flier.waypoint_points[..usize::from(flier.waypoint_count)] {
            [x, y].iter().for_each(|f| w.put(&f.to_bits().to_le_bytes()));
        }
    }
    assert!(w.at >= before + 4 + 5 * crate::map::index(count), "every flight written");
    assert!(count <= world.unit_count, "a flight a unit");
}

/// The points [`flights`] wrote. An older save has none: its fliers go on from tile to tile to
/// the end of the path they had.
fn read_flights(
    world: &mut World<'_>,
    r: &mut Reader<'_>,
    (write, version): (bool, u32),
) -> Result<(), LoadError> {
    if version < 269 {
        return Ok(());
    }
    for _ in 0..r.u32()? {
        let (id, mut points) = (r.u32()?, [(0.0f32, 0.0f32); WAYPOINTS_MAX]);
        // The check pass reads the units of the save, which this world may not hold yet, so the
        // number of points comes from the save too.
        let count = usize::from(u8::from_le_bytes(r.take()?));
        for point in points.get_mut(..count).ok_or(LoadError::Malformed)? {
            *point = (r.f32()?, r.f32()?);
            if !(point.0.abs() < POINT_MAX && point.1.abs() < POINT_MAX) {
                return Err(LoadError::Malformed);
            }
        }
        if !write {
            continue;
        }
        let Some(index) = world.index_of(id) else { continue };
        let flier = world.unit_mut(index);
        if usize::from(flier.waypoint_count) == count {
            (flier.exact, flier.waypoint_points) = (true, points);
        }
    }
    assert!(r.at <= r.bytes.len(), "read inside the save");
    Ok(())
}

/// The units containers still wait for after another order took them away (version 274,
/// `Unit::awaited_by`): how many pairs, then each unit's id and the container's. A unit that
/// several wait for has a pair for each, the first left first.
fn awaited(w: &mut Writer<'_>, world: &World<'_>) {
    let waited = || world.units().iter().flat_map(|u| u.awaited_by.iter().map(|by| (u.id, by)));
    let count = u32::try_from(waited().count()).expect("bounded by the units");
    w.put(&count.to_le_bytes());
    for (unit, transport) in waited() {
        w.put(&unit.to_le_bytes());
        w.put(&transport.to_le_bytes());
    }
    assert!(count == 0 || world.unit_count > 0, "pairs of the units there are");
    assert!(waited().all(|(unit, transport)| unit != transport), "not itself");
}

/// What [`awaited`] wrote; none in an older save.
fn read_awaited(
    world: &mut World<'_>,
    r: &mut Reader<'_>,
    (write, version): (bool, u32),
) -> Result<(), LoadError> {
    let count = if version < 274 { 0 } else { r.u32()? };
    for _ in 0..count {
        let (unit, transport) = (r.u32()?, r.u32()?);
        if unit == transport || transport == u32::MAX {
            return Err(LoadError::Malformed);
        }
        if let Some(index) = world.index_of(unit).filter(|_| write) {
            let awaiting = &mut world.unit_mut(index).awaited_by;
            if awaiting.full_for(transport) {
                return Err(LoadError::Malformed);
            }
            awaiting.add(transport);
        }
    }
    assert!(version >= 274 || count == 0, "an older save has none");
    assert!(r.at <= r.bytes.len(), "read inside the save");
    Ok(())
}

/// The dead that containers still wait for (version 301, `Unit::awaited_dead`): how many
/// containers have any, then each one's id, its dead and the population they take.
fn dead_awaited(w: &mut Writer<'_>, world: &World<'_>) {
    let before = w.at;
    let holding = || world.units().iter().filter(|u| u.awaited_dead != (0, 0));
    let count = holding().count();
    w.put(&u32::try_from(count).expect("bounded by the units").to_le_bytes());
    for container in holding() {
        w.put(&container.id.to_le_bytes());
        w.put(&container.awaited_dead.0.to_le_bytes());
        w.put(&container.awaited_dead.1.to_le_bytes());
    }
    assert!(count <= world.units().len(), "a set a container");
    assert_eq!(w.at - before, 4 + 8 * count, "the entries");
}

/// What [`dead_awaited`] wrote; none in an older save.
fn read_dead_awaited(
    world: &mut World<'_>,
    r: &mut Reader<'_>,
    (write, version): (bool, u32),
) -> Result<(), LoadError> {
    let count = if version < 301 { 0 } else { r.u32()? };
    for _ in 0..count {
        let (container, dead) = (r.u32()?, (r.u16()?, r.u16()?));
        if dead.0 == 0 {
            return Err(LoadError::Malformed);
        }
        if let Some(index) = world.index_of(container).filter(|_| write) {
            world.unit_mut(index).awaited_dead = dead;
        }
    }
    assert!(version >= 301 || count == 0, "an older save has none");
    assert!(r.at <= r.bytes.len(), "read inside the save");
    Ok(())
}

/// The airplanes queued at the airports (version 305, `crate::air_queues`): how many places,
/// then each one's airport, airplane and queue.
fn air_places(w: &mut Writer<'_>, world: &World<'_>) {
    let before = w.at;
    let places = world.air_queues.all();
    w.put(&u32::try_from(places.len()).expect("bounded").to_le_bytes());
    for word in places.iter().flat_map(crate::air_queues::Place::words) {
        w.put(&word.to_le_bytes());
    }
    assert!(places.len() <= crate::air_queues::PLACES_MAX, "bounded");
    assert_eq!(w.at - before, 4 + 4 * crate::air_queues::WORDS * places.len(), "the places");
}

/// What [`air_places`] wrote; an older save's came with its units ([`read_units`]).
fn read_air_places(
    world: &mut World<'_>,
    r: &mut Reader<'_>,
    (write, version): (bool, u32),
) -> Result<(), LoadError> {
    if version < 305 {
        return Ok(());
    }
    let count = r.u32()?;
    if crate::map::index(count) > crate::air_queues::PLACES_MAX {
        return Err(LoadError::Malformed);
    }
    let mut queues = crate::air_queues::AirQueues::EMPTY;
    for _ in 0..count {
        let place = crate::air_queues::Place::from_words([r.u32()?, r.u32()?, r.u32()?]);
        if !place.is_some_and(|place| queues.push(place)) {
            return Err(LoadError::Malformed);
        }
    }
    if write {
        world.air_queues = queues;
    }
    assert_eq!(queues.all().len(), crate::map::index(count), "each place");
    assert!(r.at <= r.bytes.len(), "read inside the save");
    Ok(())
}

/// What a file's air traffic totals had besides (version 314,
/// `crate::traffic_load::AirLoaded`): a save that ends without it, an older one too, has none.
fn read_air_loaded(
    world: &mut World<'_>,
    r: &mut Reader<'_>,
    (write, version): (bool, u32),
) -> Result<(), LoadError> {
    let mut words = [0u32; crate::traffic_load::LOADED_WORDS];
    if version >= 314 && r.at < r.bytes.len() {
        for word in &mut words {
            *word = r.u32()?;
        }
    }
    if write {
        world.air_loaded = crate::traffic_load::AirLoaded::from_words(&words);
    }
    assert!(r.at <= r.bytes.len(), "read inside the save");
    assert!(version >= 314 || words == [0; crate::traffic_load::LOADED_WORDS], "none before");
    Ok(())
}

/// The sources of the units' kept effects (version 276, `crate::areas`): how many units hold
/// any, then each one's slot (a deleted unit's effects stay listed), the hero its morale is
/// read from, and whose effects were listed at its point, and which.
fn area_sources(w: &mut Writer<'_>, world: &World<'_>) {
    let before = w.at;
    let holds = |unit: &&Unit| unit.morale_from != 0 || unit.area_point.is_some();
    let count = u32::try_from(world.units().iter().filter(holds).count()).expect("bounded");
    w.put(&count.to_le_bytes());
    for (index, unit) in (0u32..).zip(world.units()).filter(|(_, unit)| holds(unit)) {
        w.put(&index.to_le_bytes());
        w.put(&unit.morale_from.to_le_bytes());
        w.put(&[unit.area_source.owner]);
        w.put(&unit.area_source.class.to_le_bytes());
        unit.area_source.effects.iter().for_each(|id| w.put(&id.to_le_bytes()));
    }
    assert_eq!(w.at, before + 4 + 19 * crate::map::index(count), "every source written");
    assert!(count <= world.unit_count, "one a unit");
}

/// The sources [`area_sources`] wrote. An older save has none: its units' morale stands as
/// read until the next beat, and the effects listed are those their classes have now.
fn read_area_sources(
    world: &mut World<'_>,
    r: &mut Reader<'_>,
    (write, version): (bool, u32),
) -> Result<(), LoadError> {
    if version < 276 {
        let count = if write { world.unit_count } else { 0 };
        for index in 0..count {
            let unit = &world.units()[crate::map::index(index)];
            if unit.area_point.is_some() {
                let source = world.area_source(unit);
                world.unit_mut(index).area_source = source;
            }
        }
        return Ok(());
    }
    for _ in 0..r.u32()? {
        let (index, hero, [owner]) = (r.u32()?, r.u32()?, r.take::<1>()?);
        let class = u16::from_le_bytes(r.take()?);
        let mut effects = [0u16; 4];
        for id in &mut effects {
            *id = u16::from_le_bytes(r.take()?);
        }
        let known = usize::from(class) < world.rules.classes.len();
        let slot = index < crate::units::UNIT_COUNT_MAX;
        if usize::from(owner) >= PLAYER_COUNT_MAX || !known || !slot {
            return Err(LoadError::Malformed);
        }
        // A slot past the save's units holds nothing.
        if !write || index >= world.unit_count {
            continue;
        }
        let unit = world.unit_mut(index);
        (unit.morale_from, unit.area_source) =
            (hero, crate::areas::Source { owner, class, effects });
    }
    assert!(r.at <= r.bytes.len(), "read inside the save");
    assert!(version <= VERSION, "a known version");
    Ok(())
}

/// The heights of the initial contact points that have one, the airplanes' (version 278,
/// `Unit::contact_height`): how many, then each unit's id and its height.
fn contact_heights(w: &mut Writer<'_>, world: &World<'_>) {
    let high = || world.units().iter().filter(|u| u.contact_height != 0.0);
    let count = u32::try_from(high().count()).expect("bounded by the units");
    w.put(&count.to_le_bytes());
    for unit in high() {
        w.put(&unit.id.to_le_bytes());
        w.put(&unit.contact_height.to_bits().to_le_bytes());
    }
    assert!(count <= world.unit_count, "a height a unit");
    assert!(high().all(|u| u.contact_height.is_finite()), "heights");
}

/// What [`contact_heights`] wrote; none in an older save, whose airplanes go back to their
/// contact points at height 0, as they did then.
fn read_contact_heights(
    world: &mut World<'_>,
    r: &mut Reader<'_>,
    (write, version): (bool, u32),
) -> Result<(), LoadError> {
    let count = if version < 278 { 0 } else { r.u32()? };
    for _ in 0..count {
        let (unit, height) = (r.u32()?, r.f32()?);
        if !height.is_finite() || height == 0.0 {
            return Err(LoadError::Malformed);
        }
        if let Some(index) = world.index_of(unit).filter(|_| write) {
            world.unit_mut(index).contact_height = height;
        }
    }
    assert!(version >= 278 || count == 0, "an older save has none");
    assert!(r.at <= r.bytes.len(), "read inside the save");
    Ok(())
}

/// The points of the contacts that ended (version 285, `Unit::contact_point`), where the point
/// is not the contact's own: how many, then each unit's id and the point.
fn contact_points(w: &mut Writer<'_>, world: &World<'_>) {
    let left = || {
        let kept = |u: &&Unit| u.contact_point != u.contact.unwrap_or((0.0, 0.0));
        world.units().iter().filter(kept)
    };
    let count = u32::try_from(left().count()).expect("bounded by the units");
    w.put(&count.to_le_bytes());
    for unit in left() {
        w.put(&unit.id.to_le_bytes());
        w.put(&unit.contact_point.0.to_bits().to_le_bytes());
        w.put(&unit.contact_point.1.to_bits().to_le_bytes());
    }
    assert!(count <= world.unit_count, "a point a unit");
    assert!(left().all(|u| Some(u.contact_point) != u.contact), "only points apart are written");
}

/// What [`contact_points`] wrote; none in an older save, whose ended contacts leave none.
fn read_contact_points(
    world: &mut World<'_>,
    r: &mut Reader<'_>,
    (write, version): (bool, u32),
) -> Result<(), LoadError> {
    let count = if version < 285 { 0 } else { r.u32()? };
    for _ in 0..count {
        let (unit, x, y) = (r.u32()?, r.f32()?, r.f32()?);
        if !x.is_finite() || !y.is_finite() {
            return Err(LoadError::Malformed);
        }
        if let Some(index) = world.index_of(unit).filter(|_| write) {
            world.unit_mut(index).contact_point = (x, y);
        }
    }
    assert!(version >= 285 || count == 0, "an older save has none");
    assert!(r.at <= r.bytes.len(), "read inside the save");
    Ok(())
}

/// The units made as copies of others (version 285, `Unit::copied`): how many, then each id.
fn copied_units(w: &mut Writer<'_>, world: &World<'_>) {
    let before = w.at;
    let copies = || world.units().iter().filter(|u| u.copied);
    let count = u32::try_from(copies().count()).expect("bounded by the units");
    w.put(&count.to_le_bytes());
    copies().for_each(|unit| w.put(&unit.id.to_le_bytes()));
    assert!(count <= world.unit_count, "one a unit");
    assert_eq!(w.at - before, 4 + 4 * crate::map::index(count), "a count and the ids");
}

/// What [`copied_units`] wrote; none in an older save.
fn read_copied_units(
    world: &mut World<'_>,
    r: &mut Reader<'_>,
    (write, version): (bool, u32),
) -> Result<(), LoadError> {
    let count = if version < 285 { 0 } else { r.u32()? };
    // An id a word: more than the bytes left could hold is no save's.
    if crate::map::index(count) > (r.bytes.len() - r.at) / 4 {
        return Err(LoadError::Malformed);
    }
    for _ in 0..count {
        let unit = r.u32()?;
        if let Some(index) = world.index_of(unit).filter(|_| write) {
            world.unit_mut(index).copied = true;
        }
    }
    assert!(version >= 285 || count == 0, "an older save has none");
    assert!(r.at <= r.bytes.len(), "read inside the save");
    Ok(())
}

/// The builders counted past the goals (version 299, `Unit::builders_kept`): how many units
/// have any, then each one's id and its remainder.
fn builders_kept(w: &mut Writer<'_>, world: &World<'_>) {
    let before = w.at;
    let kept = || world.units().iter().filter(|u| u.builders_kept != 0);
    let count = u32::try_from(kept().count()).expect("bounded by the units");
    w.put(&count.to_le_bytes());
    for unit in kept() {
        w.put(&unit.id.to_le_bytes());
        w.put(&i32::from(unit.builders_kept).to_le_bytes());
    }
    assert!(count <= world.unit_count, "one a unit");
    assert_eq!(w.at - before, 4 + 8 * crate::map::index(count), "a count and the remainders");
}

/// What [`builders_kept`] wrote; none in an older save.
fn read_builders_kept(
    world: &mut World<'_>,
    r: &mut Reader<'_>,
    (write, version): (bool, u32),
) -> Result<(), LoadError> {
    let count = if version < 299 { 0 } else { r.u32()? };
    // Two words a unit: more than the bytes left could hold is no save's.
    if crate::map::index(count) > (r.bytes.len() - r.at) / 8 {
        return Err(LoadError::Malformed);
    }
    for _ in 0..count {
        let (unit, kept) = (r.u32()?, i32::from_le_bytes(r.take()?));
        let kept = i16::try_from(kept).map_err(|_| LoadError::Malformed)?;
        if let Some(index) = world.index_of(unit).filter(|_| write) {
            world.unit_mut(index).builders_kept = kept;
        }
    }
    assert!(version >= 299 || count == 0, "an older save has none");
    assert!(r.at <= r.bytes.len(), "read inside the save");
    Ok(())
}

/// The swing of the Farms' stalks (version 293, `Unit::stalks`): how many have begun one, then
/// each Farm's id, its share of a step, and a word of its two places, whether they moved, and
/// (version 312) whether a dead one's body is its graphic's model and its effect has ended, and
/// (version 331) whether it never had one.
fn farm_sways(w: &mut Writer<'_>, world: &World<'_>) {
    let before = w.at;
    let still = crate::farm_mesh::Sway::default();
    let swaying = || world.units().iter().filter(|u| u.stalks != still);
    let count = u32::try_from(swaying().count()).expect("bounded by the units");
    w.put(&count.to_le_bytes());
    for unit in swaying() {
        let sway = &unit.stalks;
        w.put(&unit.id.to_le_bytes());
        w.put(&sway.progress.to_bits().to_le_bytes());
        let body = u8::from(sway.taken) | u8::from(sway.ended) << 1 | u8::from(sway.bare) << 2;
        w.put(&[sway.back, sway.forward, u8::from(sway.moved), body]);
    }
    assert!(count <= world.unit_count, "one a unit");
    assert_eq!(w.at - before, 4 + 12 * crate::map::index(count), "a count and the swings");
}

/// What [`farm_sways`] wrote; none in an older save.
fn read_farm_sways(
    world: &mut World<'_>,
    r: &mut Reader<'_>,
    (write, version): (bool, u32),
) -> Result<(), LoadError> {
    let count = if version < 293 { 0 } else { r.u32()? };
    // Three words a Farm: more than the bytes left could hold is no save's.
    if crate::map::index(count) > (r.bytes.len() - r.at) / 12 {
        return Err(LoadError::Malformed);
    }
    for _ in 0..count {
        let (unit, progress) = (r.u32()?, r.f32()?);
        let [back, forward, moved, body] = r.take::<4>()?;
        let (taken, ended) = (body & 1 != 0, body & 2 != 0);
        let (bare, moved) = (body & 4 != 0, moved != 0);
        let sway = crate::farm_mesh::Sway { progress, back, forward, moved, taken, ended, bare };
        if !sway.sound() || body > if version < 331 { 3 } else { 7 } || bare && !ended {
            return Err(LoadError::Malformed);
        }
        if let Some(index) = world.index_of(unit).filter(|_| write) {
            world.unit_mut(index).stalks = sway;
        }
    }
    // An older save's dead Farms have their graphic's model until the next update tells.
    for index in 0..if write && version < 312 { world.unit_count } else { 0 } {
        let unit = world.units()[crate::map::index(index)];
        if unit.class == crate::units::FARM && unit.animation == crate::animation::DIE {
            world.unit_mut(index).stalks.taken = !unit.alive;
        }
    }
    assert!(version >= 293 || count == 0, "an older save has none");
    assert!(r.at <= r.bytes.len(), "read inside the save");
    Ok(())
}

/// The ground kept for Farms (version 300, `crate::farm_ground`): how many, then each one's words.
fn farm_grounds(w: &mut Writer<'_>, world: &World<'_>) {
    let before = w.at;
    let kept = world.farm_grounds.all();
    w.put(&u32::try_from(kept.len()).expect("bounded").to_le_bytes());
    for one in kept {
        for word in crate::farm_ground::FarmGrounds::words(one) {
            w.put(&word.to_le_bytes());
        }
    }
    assert!(kept.len() <= crate::farm_ground::FARMS_MAX, "bounded");
    assert_eq!(w.at - before, 4 + 4 * crate::farm_ground::WORDS * kept.len(), "the entries");
}

/// What [`farm_grounds`] wrote; none in an older save.
fn read_farm_grounds(
    world: &mut World<'_>,
    r: &mut Reader<'_>,
    (write, version): (bool, u32),
) -> Result<(), LoadError> {
    let count = if version < 300 { 0 } else { r.u32()? };
    if crate::map::index(count) > crate::farm_ground::FARMS_MAX {
        return Err(LoadError::Malformed);
    }
    if write {
        world.farm_grounds.clear();
    }
    let mut seen = [0u32; crate::farm_ground::FARMS_MAX];
    for at in 0..crate::map::index(count) {
        let mut words = [0u32; crate::farm_ground::WORDS];
        for word in &mut words {
            *word = r.u32()?;
        }
        let sound = crate::farm_ground::FarmGrounds::sound(&words);
        let twice = seen[..at].contains(&words[0]);
        seen[at] = words[0];
        let taken = sound && !twice && (!write || world.farm_grounds.restore(&words));
        if !taken {
            return Err(LoadError::Malformed);
        }
    }
    assert!(version >= 300 || count == 0, "an older save has none");
    let held = world.farm_grounds.all().len();
    assert!(!write || held == crate::map::index(count), "each entry");
    Ok(())
}

/// Each player's count of the units that keep it in the game (version 287, `World::keepers`);
/// an older save's are counted afresh, as a file's load counts them (`crate::keep_alive`).
fn read_keepers(
    world: &mut World<'_>,
    r: &mut Reader<'_>,
    (write, version): (bool, u32),
) -> Result<(), LoadError> {
    if version < KEEPERS_VERSION {
        if write {
            world.recount_keepers();
        }
        return Ok(());
    }
    let mut counts = [0i32; PLAYER_COUNT_MAX];
    for count in &mut counts {
        *count = r.i32()?;
    }
    let units = i32::try_from(world.unit_count).unwrap_or(i32::MAX);
    if write && counts.iter().any(|c| *c > units) {
        return Err(LoadError::Malformed);
    }
    if write {
        world.set_keepers(counts);
    }
    assert!(version >= KEEPERS_VERSION, "a save that has them");
    assert!(r.at <= r.bytes.len(), "read inside the save");
    Ok(())
}

/// The marks of unreachable targets past each unit's own (version 280, `crate::given_up`): how
/// many units have any, then each one's slot, how many, and the marks, newest first.
fn older_marks(w: &mut Writer<'_>, world: &World<'_>) {
    let before = w.at;
    let units = u32::try_from(world.units_with_older_marks().count()).expect("bounded");
    w.put(&units.to_le_bytes());
    for (index, count) in world.units_with_older_marks() {
        w.put(&index.to_le_bytes());
        w.put(&u32::try_from(count).expect("a bounded pool").to_le_bytes());
        world.older_marks(index).for_each(|entry| mark(w, &entry));
    }
    assert!(w.at >= before + 4 + 24 * crate::map::index(units), "a mark at least each");
    assert!(units <= world.unit_count, "one a unit");
}

/// The marks [`older_marks`] wrote. An older save has none: its units kept their eight newest.
fn read_older_marks(
    world: &mut World<'_>,
    r: &mut Reader<'_>,
    (write, version): (bool, u32),
) -> Result<(), LoadError> {
    if write {
        world.given_up.reset();
    }
    let units = if version < 280 { 0 } else { r.u32()? };
    let (mut next, mut held) = (0u32, 0u32);
    for _ in 0..units {
        let (index, count) = (r.u32()?, r.u32()?);
        held = held.saturating_add(count);
        let room = crate::map::index(held) <= world.given_up.room();
        if index < next || index >= crate::units::UNIT_COUNT_MAX || count == 0 || !room {
            return Err(LoadError::Malformed);
        }
        next = index + 1;
        let start = r.at;
        for _ in 0..count {
            read_mark(r)?;
        }
        // A slot past the save's units holds nothing.
        if !write || index >= world.unit_count {
            continue;
        }
        // Each goes before the ones already there, so the oldest is put back first.
        for at in (0..crate::map::index(count)).rev() {
            let mut one = Reader {
                bytes: r.bytes,
                at: start + 16 * at,
                checks: None,
                queued: None,
                far: None,
            };
            let entry = read_mark(&mut one)?;
            if !world.load_older_mark(index, entry) {
                return Err(LoadError::Malformed);
            }
        }
    }
    assert!(r.at <= r.bytes.len(), "read inside the save");
    Ok(())
}

/// Each waiting goal whose standing point is not its point's own, as the unit's slot, the
/// goal's place in its queue and the point.
fn stood_apart<'a>(
    world: &'a World<'_>,
) -> impl Iterator<Item = (u32, u32, crate::goal_queues::Standing)> + 'a {
    let units = (0u32..).zip(world.units()).filter(|(_, unit)| !unit.queued.is_empty());
    let goals = units.flat_map(|(index, unit)| {
        let points = world.spots_queued(unit).iter().zip(world.standing_queued(unit));
        (0u32..).zip(points).map(move |(at, (spot, standing))| (index, at, *spot, *standing))
    });
    goals
        .filter(|(_, _, spot, standing)| spot.map(|(x, y, _)| (x, y)) != *standing)
        .map(|(index, at, _, standing)| (index, at, standing))
}

/// The standing points of the waiting gather goals (version 283, `crate::goal_queues`): how
/// many lie apart from their goal's point, then each one's unit, place, flag and point.
fn standing_points(w: &mut Writer<'_>, world: &World<'_>) {
    let before = w.at;
    let count = u32::try_from(stood_apart(world).count()).expect("bounded by the arena");
    w.put(&count.to_le_bytes());
    for (index, at, standing) in stood_apart(world) {
        let (x, y) = standing.unwrap_or((0.0, 0.0));
        [index, at].iter().for_each(|v| w.put(&v.to_le_bytes()));
        w.put(&[u8::from(standing.is_some())]);
        [x, y].iter().for_each(|v| w.put(&v.to_bits().to_le_bytes()));
    }
    assert_eq!(w.at, before + 4 + 17 * crate::map::index(count), "each written");
    assert!(count <= world.goals_held(), "one a goal at most");
}

/// What [`standing_points`] wrote. In an older save each waiting goal stands at its point, as
/// [`World::goals_restore`] leaves it.
fn read_standing_points(
    world: &mut World<'_>,
    r: &mut Reader<'_>,
    (write, version): (bool, u32),
) -> Result<(), LoadError> {
    let count = if version < 283 { 0 } else { r.u32()? };
    for _ in 0..count {
        let (index, at, some, x, y) = (r.u32()?, r.u32()?, r.bool()?, r.f32()?, r.f32()?);
        if !(0.0..1024.0).contains(&x) || !(0.0..1024.0).contains(&y) {
            return Err(LoadError::Malformed);
        }
        if !write {
            continue;
        }
        let unit = world.units().get(crate::map::index(index)).copied();
        let Some(unit) = unit.filter(|u| at < u.queued.len()) else { continue };
        let at_goal = crate::map::index(at);
        let gather = matches!(world.goals_queued(&unit)[at_goal].target, Target::Gather { .. });
        // Or the first waypoint of a walk to one, which lies with its points.
        // A build goal waits with a point of its own, or the walk to one does.
        if some || gather || world.spots_queued(&unit)[at_goal].is_some() {
            world.goal_stands(index, at, some.then_some((x, y)));
        }
    }
    assert!(version >= 283 || count == 0, "an older save has none");
    assert!(r.at <= r.bytes.len(), "read inside the save");
    Ok(())
}

/// The goals waiting behind the heads of goal queues 1 to 3 (version 230,
/// `crate::queue_tails`): how many, then each with its unit's id and its queue.
fn queue_tails(w: &mut Writer<'_>, world: &World<'_>) {
    let before = w.at;
    let held = world.queue_tails.entries();
    w.put(&u32::try_from(held.len()).expect("a bounded list").to_le_bytes());
    for tail in held {
        w.put(&tail.unit.to_le_bytes());
        w.put(&[tail.queue]);
        goal(w, &tail.goal);
    }
    assert!(w.at >= before + 4 + 16 * held.len(), "every goal written");
    assert!(held.len() <= crate::queue_tails::TAILS_MAX, "a bounded list");
}

/// The goals [`queue_tails`] wrote. A patrol is never appended to these queues, so one is
/// refused, as its group would not be checked.
fn read_queue_tails(
    world: &mut World<'_>,
    r: &mut Reader<'_>,
    write: bool,
) -> Result<(), LoadError> {
    let count = r.u32()?;
    if crate::map::index(count) > crate::queue_tails::TAILS_MAX {
        return Err(LoadError::Malformed);
    }
    if write {
        world.queue_tails.clear();
    }
    for _ in 0..count {
        let (unit, queue) = (r.u32()?, u8::from_le_bytes(r.take()?));
        let goal = read_goal(r)?;
        let known = goal.is_some() && !matches!(goal.target, Target::Patrol { .. });
        if !(1..=3).contains(&queue) || !known {
            return Err(LoadError::Malformed);
        }
        if write {
            world.queue_tails.push(crate::queue_tails::Tail { unit, queue, goal });
        }
    }
    assert!(!write || world.queue_tails.entries().len() == crate::map::index(count), "each");
    assert!(r.at <= r.bytes.len(), "read inside the save");
    Ok(())
}

/// Whether every patrol goal of `unit` names a point of a live group. (A converted unit can
/// patrol its old owner's group, so the owner is not compared.) A body keeps the goals it died
/// with, and its group may since have been released or taken again
/// (`World::release_patrol_groups` counts the living), so its goals need only name a slot. A
/// lost point (`Target::Patrol`) lies on the map, `side` tiles a side.
fn patrols_known(
    unit: &Unit,
    queued: &[Goal],
    (groups, side): (&crate::patrol::Table, u32),
) -> bool {
    let known = core::iter::once(&unit.goal).chain(queued).all(|goal| match goal.target {
        Target::Patrol { group, point, lost, .. } => {
            if lost.is_some_and(|held| u32::from(held.tile.0.max(held.tile.1)) >= side) {
                return false;
            }
            let held = groups.get(usize::from(group));
            let body = !unit.alive && usize::from(point) < crate::patrol::POINTS_MAX;
            // A goal on a town's group with no point left keeps the one it lost.
            let emptied = |g: &crate::patrol::Group| g.count == 0 && point == 0 && lost.is_some();
            held.is_some_and(|g| body || g.live && (point < g.count || emptied(g)))
        }
        _ => true,
    });
    assert!(groups.len() == crate::patrol::GROUPS_MAX, "the whole table");
    assert!(usize::from(unit.queue_length) <= QUEUE_MAX, "a unit read whole");
    known
}

/// The calamities in progress, after the next calamity's serial (version 172, with each one's
/// serial and `Begin`'s height).
fn calamities(w: &mut Writer<'_>, world: &World<'_>) {
    let live = world.calamities();
    w.put(&world.calamity_serial.to_le_bytes());
    w.put(&u32::try_from(live.len()).expect("bounded").to_le_bytes());
    for c in live {
        w.put(&c.serial.to_le_bytes());
        w.put(&[c.class, c.player, u8::from(c.cracked)]);
        [c.caster, c.x.to_bits(), c.y.to_bits(), c.elapsed.to_bits(), c.delay.to_bits()]
            .iter()
            .for_each(|v| w.put(&v.to_le_bytes()));
        w.put(&c.pulse.to_le_bytes());
        w.put(&c.clock.to_le_bytes());
        w.put(&c.spread_clock.to_le_bytes());
        w.put(&c.since_spread.to_le_bytes());
        w.put(&c.storm.to_le_bytes());
        w.put(&c.home.0.to_bits().to_le_bytes());
        w.put(&c.home.1.to_bits().to_le_bytes());
        w.put(&c.height.to_bits().to_le_bytes());
        w.put(&[u8::from(c.returned) | u8::from(c.ended) << 1]);
        quake(w, &c.quake);
        w.put(&c.infected_count.to_le_bytes());
        c.afflicted().iter().for_each(|id| w.put(&id.to_le_bytes()));
    }
    assert!(live.len() <= crate::calamity::CALAMITIES_MAX, "a bounded list");
    assert!(live.iter().all(|c| usize::from(c.player) < PLAYER_COUNT_MAX), "players' casts");
}

/// An earthquake's cracks and shake (version 161): the count, each crack's far end, the
/// accumulator, the direction and when it was drawn.
fn quake(w: &mut Writer<'_>, quake: &crate::calamity_quake::Quake) {
    let start = w.at;
    w.put(&[quake.crack_count]);
    for &(x, y) in quake.cracks() {
        w.put(&x.to_bits().to_le_bytes());
        w.put(&y.to_bits().to_le_bytes());
    }
    [quake.shake.to_bits(), quake.angle.to_bits(), quake.shaken_at]
        .iter()
        .for_each(|v| w.put(&v.to_le_bytes()));
    assert_eq!(w.at - start, 13 + 8 * usize::from(quake.crack_count), "its bytes");
    assert!(usize::from(quake.crack_count) <= crate::calamity_quake::CRACKS_MAX);
}

/// An earthquake's cracks and shake, as `quake` wrote them.
fn read_quake(r: &mut Reader<'_>) -> Result<crate::calamity_quake::Quake, LoadError> {
    let before = r.at;
    let mut quake = crate::calamity_quake::Quake::NONE;
    quake.crack_count = u8::from_le_bytes(r.take()?);
    if usize::from(quake.crack_count) > crate::calamity_quake::CRACKS_MAX {
        return Err(LoadError::Malformed);
    }
    for crack in quake.cracks.iter_mut().take(usize::from(quake.crack_count)) {
        *crack = (r.f32()?, r.f32()?);
    }
    (quake.shake, quake.angle, quake.shaken_at) = (r.f32()?, r.f32()?, r.u32()?);
    let finite = quake.cracks().iter().all(|(x, y)| x.is_finite() && y.is_finite());
    if !finite
        || !quake.shake.is_finite()
        || quake.shake < 0.0
        || quake.angle.is_nan()
        || quake.angle.abs() > 4.0
    {
        return Err(LoadError::Malformed);
    }
    assert!(usize::from(quake.crack_count) <= crate::calamity_quake::CRACKS_MAX, "checked");
    let cracks = usize::from(quake.crack_count);
    assert_eq!(r.at - before, 1 + 8 * cracks + 12, "the count, the cracks, three words");
    Ok(quake)
}

/// The units a calamity afflicts, as `calamities` wrote them; their count was a byte before
/// version 280.
fn read_afflicted(
    r: &mut Reader<'_>,
    version: u32,
) -> Result<([u32; crate::calamity::INFECTED_MAX], u16), LoadError> {
    let count = if version < 280 {
        u16::from(u8::from_le_bytes(r.take()?))
    } else {
        u16::from_le_bytes(r.take()?)
    };
    if usize::from(count) > crate::calamity::INFECTED_MAX {
        return Err(LoadError::Malformed);
    }
    let mut infected = [0u32; crate::calamity::INFECTED_MAX];
    for slot in infected.iter_mut().take(usize::from(count)) {
        *slot = r.u32()?;
    }
    assert!(usize::from(count) <= crate::calamity::INFECTED_MAX, "a bounded list");
    assert!(r.at <= r.bytes.len(), "read inside the save");
    Ok((infected, count))
}

/// The calamities in progress, as `calamities` wrote them.
fn read_calamities(
    world: &mut World<'_>,
    r: &mut Reader<'_>,
    (version, write): (u32, bool),
) -> Result<(), LoadError> {
    let next_serial = r.u32()?;
    let count = crate::map::index(r.u32()?);
    if count > crate::calamity::CALAMITIES_MAX {
        return Err(LoadError::Malformed);
    }
    let mut serials = 0..next_serial;
    for at in 0..count {
        // In play in casting order, so their serials rise, each below the next one's.
        let serial = r.u32()?;
        if !serials.contains(&serial) {
            return Err(LoadError::Malformed);
        }
        serials.start = serial + 1;
        let (class, player, cracked) =
            (u8::from_le_bytes(r.take()?), u8::from_le_bytes(r.take()?), r.bool()?);
        let (caster, x, y) = (r.u32()?, r.f32()?, r.f32()?);
        let (elapsed, delay) = (r.f32()?, r.f32()?);
        let pulse = i32::from_le_bytes(r.take()?);
        let clock = r.f32()?;
        let (spread_clock, since_spread, storm) = (r.f32()?, r.f32()?, r.u32()?);
        // A Time Warp's delay is a yaw, which may be negative.
        let turned =
            world.calamity_class(class).is_some_and(|c| c.kind == crate::calamity::KIND_TIME_WARP)
                && delay.abs() <= crate::exit_spot::PLAIN_YAW;
        let timed = [elapsed, spread_clock, since_spread].iter().all(|t| *t >= 0.0)
            && (delay >= 0.0 || turned);
        let home = (r.f32()?, r.f32()?);
        let height = r.f32()?;
        let flags = u8::from_le_bytes(r.take()?);
        let quake = read_quake(r)?;
        let (infected, infected_count) = read_afflicted(r, version)?;
        let (returned, ended) = (flags & 1 != 0, flags & 2 != 0);
        if !timed || flags > 3 || !home.0.is_finite() || !home.1.is_finite() || !height.is_finite()
        {
            return Err(LoadError::Malformed);
        }
        if usize::from(player) >= PLAYER_COUNT_MAX || world.calamity_class(class).is_none() {
            return Err(LoadError::Malformed);
        }
        if write {
            world.calamities[at] = crate::calamity::Calamity {
                class,
                serial,
                player,
                caster,
                x,
                y,
                elapsed,
                delay,
                pulse,
                cracked,
                clock,
                infected,
                infected_count,
                spread_clock,
                since_spread,
                storm,
                home,
                returned,
                ended,
                quake,
                height,
            };
        }
    }
    if write {
        world.calamity_count = count;
        world.calamity_serial = next_serial;
        if version < MARKS_VERSION {
            world.mark_all_afflicted();
        }
    }
    assert!(!write || world.calamity_count == count, "the list as saved");
    assert!(serials.start <= next_serial, "every serial below the next");
    assert!(r.at <= r.bytes.len(), "read inside the save");
    Ok(())
}

/// The commands added after the first nine, by their save tag.
/// The words of the original's train-or-research message and building placement, the in-game
/// resignation, the host's civilization timer and a civilization purchase's part.
fn on_selection_words(action: Action) -> (u8, u32, u32, u32) {
    let words = match action {
        Action::Produce { named, tech, five } => {
            (PRODUCE_TAG, named, u32::from_ne_bytes(tech.to_ne_bytes()), u32::from(five))
        }
        Action::Unproduce { named, tech, five } => {
            (UNPRODUCE_TAG, named, u32::from_ne_bytes(tech.to_ne_bytes()), u32::from(five))
        }
        Action::PlaceBuilding { x, y, tech, shift } => {
            (PLACE_BUILDING_TAG + u8::from(shift), x, y, u32::from_ne_bytes(tech.to_ne_bytes()))
        }
        Action::Concede => (CONCEDE_TAG, 0, 0, 0),
        Action::GameSaved => (GAME_SAVED_TAG, 0, 0, 0),
        Action::CivilizationTimerExpired { warning } => {
            (CIVILIZATION_TIMER_TAG, u32::from(warning), 0, 0)
        }
        // A civilization purchase's part: its codes follow (`command_tail`).
        Action::CivilizationPurchase { player, count, first, last, .. } => {
            let marks = u32::from(first) | u32::from(last) << 1;
            (CIVILIZATION_PURCHASE_TAG, u32::from(player), u32::from(count), marks)
        }
        // A civilization request's part: its codes follow too.
        Action::CivilizationRequest { player, count, first, last, premade, .. } => {
            let marks = u32::from(first) | u32::from(last) << 1 | u32::from(premade) << 2;
            (CIVILIZATION_REQUEST_TAG, u32::from(player), u32::from(count), marks)
        }
        _ => unreachable!("only the orders on the selection come here"),
    };
    assert!((PRODUCE_TAG..TAG_END).contains(&words.0), "their tags");
    words
}

/// The original's train-or-research message and building placement on the selection, the
/// host's civilization timer (version 198), a click's point and an airport's appended command
/// (version 230).
fn on_selection_action(tag: u8, (a, b, c): (u32, u32, u32)) -> Result<Action, LoadError> {
    let action = match tag {
        PRODUCE_TAG if c <= 1 => {
            Action::Produce { named: a, tech: i32::from_ne_bytes(b.to_ne_bytes()), five: c == 1 }
        }
        UNPRODUCE_TAG if c <= 1 => {
            Action::Unproduce { named: a, tech: i32::from_ne_bytes(b.to_ne_bytes()), five: c == 1 }
        }
        PLACE_BUILDING_TAG | PLACE_SHIFTED_TAG => Action::PlaceBuilding {
            x: a,
            y: b,
            tech: i32::from_ne_bytes(c.to_ne_bytes()),
            shift: tag == PLACE_SHIFTED_TAG,
        },
        CIVILIZATION_TIMER_TAG if a <= 1 && (b, c) == (0, 0) => {
            Action::CivilizationTimerExpired { warning: a == 1 }
        }
        CLICK_POINT_TAG if c == 0 => Action::ClickPoint { x: a, y: b },
        GESTURE_TAG if c == 0 => {
            let Ok(message) = u8::try_from(a) else { return Err(LoadError::Malformed) };
            Action::Gesture { message, value: b }
        }
        _ => return Err(LoadError::Malformed),
    };
    assert!((PRODUCE_TAG..TAG_END).contains(&tag), "its tags");
    assert!(!matches!(action, Action::Resign), "a later command");
    Ok(action)
}

/// The airport's order [`airport_words`] wrote.
fn read_airport_action(tag: u8, (a, b, c): (u32, u32, u32)) -> Action {
    assert!((AIRPORT_COMMAND_TAG..=SCRAMBLE_TAG).contains(&tag), "an airport's tag");
    let half = |word: u32| u16::try_from(word & 0xffff).expect("sixteen bits");
    let action = match tag {
        CLEAR_AIRPORT_TAG => Action::ClearAirport { airport: a },
        SCRAMBLE_TAG => Action::Scramble { unit: a, tile: (half(b >> 16), half(b)) },
        _ => Action::AirportCommand {
            airport: a,
            command: tag - AIRPORT_COMMAND_TAG,
            tile: (half(b >> 16) & 0x7fff, half(b)),
            target: Some(c).filter(|t| *t != u32::MAX),
            append: b >> 31 == 1,
        },
    };
    let commanded = matches!(action, Action::AirportCommand { .. });
    assert_eq!(commanded, tag < CLEAR_AIRPORT_TAG, "a command's tag");
    action
}

fn later_action(tag: u8, (a, b, c): (u32, u32, u32)) -> Result<Action, LoadError> {
    let half = |v: u32| u16::try_from(v).map_err(|_| LoadError::Malformed);
    let action = match tag {
        9 => Action::MoveAt { unit: a, goal: (half(b >> 16)?, half(b & 0xffff)?), pace: half(c)? },
        10 => Action::Tribute {
            to: u8::try_from(a).map_err(|_| LoadError::Malformed)?,
            resource: u8::try_from(b).map_err(|_| LoadError::Malformed)?,
            amount: c,
        },
        11 => Action::Cast {
            unit: a,
            tech: i32::from_ne_bytes(b.to_ne_bytes()),
            tile: (half(c >> 16)?, half(c & 0xffff)?),
        },
        13 => Action::Stop { unit: a },
        15 => Action::Explore { unit: a },
        17 => Action::Delete { unit: a },
        19 | 20 => {
            let stat = u8::try_from(b).map_err(|_| LoadError::Malformed)?;
            if tag == 19 {
                Action::Improve { unit: a, stat }
            } else {
                Action::Unimprove { unit: a, stat }
            }
        }
        18 => Action::SetRally {
            building: a,
            tile: (half(b >> 16)?, half(b & 0xffff)?),
            target: c.wrapping_sub(1),
        },
        16 => Action::Dequeue { building: a, tech: i32::from_ne_bytes(b.to_ne_bytes()) },
        14 => Action::SetBehavior {
            unit: a,
            stance: u8::try_from(b).map_err(|_| LoadError::Malformed)?,
        },
        21 => Action::Garrison { unit: a, container: b },
        22 => Action::Patrol { unit: a, x: half(b)?, y: half(c)? },
        23 => Action::Load { unit: a, transport: b },
        24 => Action::Unload { transport: a, x: half(b)?, y: half(c)? },
        25 => Action::Select { unit: a },
        26 => Action::Unselect { unit: a },
        27 => Action::AttackGround { unit: a, tile: (half(b >> 16)?, half(b & 0xffff)?) },
        28 if b <= 1 => Action::Lock { unit: a, locked: b == 1 },
        29 => Action::Heal { unit: a, target: b },
        30 => Action::Replant { granary: a },
        31 => Action::Disband { unit: a },
        32 => Action::SelfDestruct { unit: a },
        AIRPORT_COMMAND_TAG..=SCRAMBLE_TAG => read_airport_action(tag, (a, b, c)),
        RALLY_TIMER_TAG => Action::IncrementRallyTimer {
            airport: a,
            queue: u8::try_from(b).map_err(|_| LoadError::Malformed)?,
        },
        RETURN_TO_BASE_TAG => Action::ReturnToBase { unit: a, airport: b },
        SMART_FARMERS_TAG..UNLOAD_PASSENGER_TAG => {
            Action::SmartFarmers { unit: a, granary: b, first: tag > SMART_FARMERS_TAG }
        }
        UNLOAD_PASSENGER_TAG => Action::UnloadPassenger { transport: a, unit: b },
        CANCEL_PRODUCTION_TAG => Action::CancelProduction { building: a },
        FLARE_TAG => Action::Flare { tile: (half(a)?, half(b)?) },
        ATTACK_PLAYERS_TAG if a <= 1 => Action::AttackPlayers { defend: a == 1 },
        GAME_SPEED_TAG => Action::GameSpeed { speed: a },
        SORT_SELECTION_TAG if b <= u32::from(u8::MAX) && c == 0 => Action::SortSelection {
            order: u8::try_from(b).map_err(|_| LoadError::Malformed)?,
            target: a,
        },
        ADD_REMOVE_TAG if a >> 24 == 0 && a & 0xfe == 0 => Action::AddRemoveResources {
            player: u8::try_from(a >> 16).map_err(|_| LoadError::Malformed)?,
            resource: u8::try_from(a >> 8 & 0xff).map_err(|_| LoadError::Malformed)?,
            amount: b,
            add: a & 1 == 1,
        },
        BUILD_GATE_TAG if c <= 4 => Action::BuildGate {
            tech: i32::from_ne_bytes(a.to_ne_bytes()),
            tile: (half(b >> 16)?, half(b & 0xffff)?),
            orientation: u8::try_from(c).map_err(|_| LoadError::Malformed)?,
        },
        REPORT_STATISTICS_TAG => Action::ReportStatistics { clicks: a, selections: b },
        DROP_OFF_TAG => Action::DropOff { unit: a, building: b },
        SHIFT_MODE_TAG if a <= 1 => Action::ShiftMode { on: a == 1, clock: b },
        GROUP_FORMATION_TAG if a <= u32::from(u8::MAX) && b <= u32::from(u8::MAX) && c == 0 => {
            Action::GroupFormation {
                message: u8::try_from(a).map_err(|_| LoadError::Malformed)?,
                value: u8::try_from(b).map_err(|_| LoadError::Malformed)?,
            }
        }
        DELETE_LEADER_TAG if a == 0 && b == 0 && c == 0 => Action::DeleteLeader,
        CHEAT_TAG if c == 0 => Action::Cheat { code: a, argument: b },
        INCREMENT_EPOCH_TAG if (a, b, c) == (0, 0, 0) => Action::IncrementEpoch,
        WORLD_VISIBLE_TAG if (a, b, c) == (0, 0, 0) => Action::ToggleWorldVisible,
        CONCEDE_TAG if (a, b, c) == (0, 0, 0) => Action::Concede,
        GAME_SAVED_TAG if (a, b, c) == (0, 0, 0) => Action::GameSaved,
        PRODUCE_TAG..TAG_END => on_selection_action(tag, (a, b, c))?,
        QUEUE_TAG..RETURN_TO_BASE_TAG => read_queued_order(tag, (a, b, c))?,
        _ => return Err(LoadError::Malformed),
    };
    assert!((9..TAG_END).contains(&tag), "a later command's tag");
    assert!(!matches!(action, Action::Resign), "never the first commands");
    Ok(action)
}

/// What each computer player knows of each player (`computer::intelligence::File`), observer
/// by observer. A strength that is not a finite, non-negative number is refused.
fn read_intelligence(
    world: &mut World<'_>,
    r: &mut Reader<'_>,
    write: bool,
) -> Result<(), LoadError> {
    use crate::computer::intelligence::{FILE_WORDS, File};
    use crate::computer::standing::{STOOD_WORDS, Stood};
    // Observer by observer, a row at a time (version 197 added the site counts and the box,
    // 213 the wonder share);
    // a load writes only on its second pass, after the first has read every file whole.
    let mut counts = [[0u32; PLAYER_COUNT_MAX]; PLAYER_COUNT_MAX];
    if write {
        world.standing.reset();
    }
    for (observer, counted) in counts.iter_mut().enumerate() {
        let mut row = [File::default(); PLAYER_COUNT_MAX];
        for (file, count) in row.iter_mut().zip(counted) {
            let mut words = [0u32; FILE_WORDS];
            for word in &mut words {
                *word = r.u32()?;
            }
            *file = File::from_words(words).ok_or(LoadError::Malformed)?;
            *count = file.armies;
        }
        assert!(row.iter().all(|f| f.strength.is_finite()), "finite strengths");
        if write {
            world.intelligence[observer] = row;
            assert_eq!(world.intelligence[observer], row, "the files as saved");
        }
    }
    for (observer, row) in counts.iter().enumerate() {
        for (observed, count) in row.iter().enumerate() {
            for at in 0..crate::map::index(*count) {
                let mut words = [0u32; STOOD_WORDS];
                for word in &mut words {
                    *word = r.u32()?;
                }
                let stood = Stood::from_words(words).ok_or(LoadError::Malformed)?;
                if write {
                    world.standing.load((observer, observed), at, stood);
                }
            }
        }
    }
    assert!(r.at <= r.bytes.len(), "read inside the save");
    Ok(())
}

/// Each computer player's groups and aid packages (`computer::groups`, `computer::aid`). A
/// mission, state, slot or threat no game makes is refused.
fn read_groups(
    world: &mut World<'_>,
    r: &mut Reader<'_>,
    (write, version): (bool, u32),
) -> Result<(), LoadError> {
    use crate::computer::groups::{Room, older};
    // Each group goes straight to the world on the writing pass: the table of all of them is too
    // large for the stack. What they hold must fit their player's pools, as it did when saved.
    let mut rooms = [Room::default(); PLAYER_COUNT_MAX];
    for (player, slot) in crate::computer::groups::store::Groups::slots() {
        if write {
            world.groups.clear(player, slot);
        }
        let old = version < 271;
        let kept = match version {
            ..271 => older::OLD_GROUPS,
            271..282 => older::LIMITED_GROUPS,
            _ => crate::computer::groups::GROUPS_MAX,
        };
        if slot >= kept {
            continue;
        }
        let mut first = Some(r.u32()?).filter(|word| *word != 0);
        // A group in use has a mission; a free slot is the one word above.
        match first {
            None => continue,
            Some(word) if word & 0x7f == 0 => return Err(LoadError::Malformed),
            Some(_) => {}
        }
        let mut next = || first.take().map_or_else(|| r.u32(), Ok);
        let room = if old {
            world.groups.take_old_words((player, slot), &mut next, write)?
        } else {
            world.groups.take_words((player, slot), &mut next, write)?
        };
        let all = &mut rooms[usize::from(player)];
        *all = room.and_then(|room| all.and(room)).ok_or(LoadError::Malformed)?;
    }
    // Each player's packages go straight to the world on the writing pass, as the groups do.
    for player in 0..PLAYER_COUNT_MAX {
        let mut failed = None;
        let read = crate::computer::aid::read(&mut || r.u32().map_err(|e| failed = Some(e)).ok());
        let packages = read.ok_or(failed.unwrap_or(LoadError::Malformed))?;
        assert!(packages.iter().all(|p| p.threat.is_finite()), "finite threats");
        if write {
            world.aid[player] = packages;
        }
    }
    use crate::computer::research::{RESEARCH_WORDS, Research};
    let mut research = [Research::default(); PLAYER_COUNT_MAX];
    for entry in &mut research {
        let mut words = [0u32; RESEARCH_WORDS];
        for word in &mut words {
            *word = r.u32()?;
        }
        *entry =
            Research::from_words(&words, world.rules.techs.len()).ok_or(LoadError::Malformed)?;
    }
    assert!(research.iter().all(|e| e.count as usize <= crate::computer::research::CANDIDATES_MAX));
    if write {
        world.research = research;
    }
    assert!(r.at <= r.bytes.len(), "read inside the save");
    Ok(())
}

/// Each computer player's resource centers, wall manager and gatherer lists
/// (`computer::expansion`, `computer::walls`, `computer::gatherers`). A count, a flag or a box no game makes is refused.
fn read_estates(
    world: &mut World<'_>,
    r: &mut Reader<'_>,
    (write, version): (bool, u32),
) -> Result<(), LoadError> {
    use crate::computer::walls::Walls;
    use crate::computer::{expansion::Centers, older, older_explorers};
    // Each player's centers go straight to the world on the writing pass: the list of all of
    // them is too large for the stack.
    for player in 0..PLAYER_COUNT_MAX {
        let mut failed = None;
        let next = &mut || r.u32().map_err(|error| failed = Some(error)).ok();
        let older = version < older::VERSION;
        let kept = write.then_some(&mut world.centers[player]);
        let read = if older { older::centers(next, kept) } else { Centers::read(next, kept) };
        let count = read.ok_or(failed.unwrap_or(LoadError::Malformed))?;
        assert!(usize::from(count) <= crate::computer::expansion::CENTERS_MAX);
    }
    for player in 0..PLAYER_COUNT_MAX {
        let mut failed = None;
        let next = &mut || r.u32().map_err(|e| failed = Some(e)).ok();
        let walls = if version < older_explorers::VERSION {
            older_explorers::walls(next).and_then(|words| {
                let mut words = words.into_iter();
                Walls::read(&mut || words.next())
            })
        } else {
            Walls::read(next)
        };
        let walls = walls.ok_or(failed.unwrap_or(LoadError::Malformed))?;
        if write {
            world.walls[player] = walls;
            assert_eq!(world.walls[player], walls, "the walls as saved");
        }
    }
    // Each player's gatherer lists (`computer::gatherers`), straight to the world as the
    // centers go.
    for player in 0..PLAYER_COUNT_MAX {
        let mut failed = false;
        let gatherers = crate::computer::gatherers::Gatherers::read(&mut || {
            let word = r.u32().ok();
            failed |= word.is_none();
            word
        });
        let gatherers = gatherers.ok_or(LoadError::Malformed)?;
        assert!(!failed, "every word read");
        if write {
            world.gatherers[player] = gatherers;
        }
    }
    assert!(r.at <= r.bytes.len(), "read inside the save");
    Ok(())
}

/// The unit managers' records (version 191), restored whole or refused.
fn read_records(world: &mut World<'_>, r: &mut Reader<'_>, write: bool) -> Result<(), LoadError> {
    let mut failed = None;
    let mut next = || match r.u32() {
        Ok(word) => Some(word),
        Err(error) => {
            failed = Some(error);
            None
        }
    };
    let restored = world.records.restore(&mut next, write);
    if let Some(error) = failed {
        return Err(error);
    }
    restored.ok_or(LoadError::Malformed)?;
    assert!(r.at <= r.bytes.len(), "read inside the save");
    Ok(())
}

/// The computer players' own state (`computer::State`), then the hit mailboxes and the lent
/// cost reductions, their personnel pools, and what an original's save gave them until they
/// start. A state no game makes, or a computer player in a slot no player holds, is refused.
/// Each part is read in a function of its own, so that only one of them is on the stack.
fn read_computer_state(
    world: &mut World<'_>,
    r: &mut Reader<'_>,
    (write, version): (bool, u32),
) -> Result<(), LoadError> {
    use crate::computer::{LENT_WORDS, State, older, older_explorers};
    let before = version < older_explorers::VERSION;
    let mut failed = None;
    let next = &mut || r.u32().map_err(|error| failed = Some(error)).ok();
    // Straight into the world on the second pass, after the first has checked it all: the
    // sixteen players are too large to gather on the stack.
    let into = write.then_some(&mut *world.computer_state);
    let state = if version < older::VERSION {
        older::state(next, before, into)
    } else {
        State::read(next, into).map(|state| (state, older_explorers::Asked::default()))
    };
    let (state, asked) = state.ok_or(failed.unwrap_or(LoadError::Malformed))?;
    let mut lent = [0u32; LENT_WORDS];
    for word in &mut lent {
        *word = r.u32()?;
    }
    let lent = crate::computer::lent_from_words(&lent).ok_or(LoadError::Malformed)?;
    // The favorites a load drew (version 152), held only until the computer players start.
    let mut drawn = [0u32; crate::computer::new_epoch::DRAWN_WORDS];
    for word in &mut drawn {
        *word = r.u32()?;
    }
    let drawn = crate::computer::new_epoch::drawn_from_words(&drawn).ok_or(LoadError::Malformed)?;
    if state.started && drawn.iter().any(Option::is_some) {
        return Err(LoadError::Malformed);
    }
    // The timers `CreateGame`'s computer players were constructed with (version 174), held
    // only until the computer players start.
    let mut constructed = [0u32; crate::create_game::CONSTRUCTED_WORDS];
    for word in &mut constructed {
        *word = r.u32()?;
    }
    let constructed =
        crate::create_game::constructed_from_words(&constructed).ok_or(LoadError::Malformed)?;
    if state.started && constructed.iter().any(Option::is_some) {
        return Err(LoadError::Malformed);
    }
    for (slot, (reduction, catch_up)) in lent.cost_reduction.iter().zip(&lent.catch_up).enumerate()
    {
        let player = u8::try_from(slot).expect("a player slot");
        let held = state.slots >> slot & 1 == 1 || reduction.is_some() || catch_up.is_some();
        let held = held || drawn[slot].is_some() || constructed[slot].is_some();
        if held && world.player(player).is_none() {
            return Err(LoadError::Shape);
        }
    }
    if write {
        let world = &mut world.computer_state;
        (world.hits, world.cost_reduction, world.catch_up) =
            (lent.hits, lent.cost_reduction, lent.catch_up);
        (world.drawn, world.constructed) = (drawn, constructed);
        // Every computer player a load brings back rebuilds its centers at its next think
        // (`EEComputerPlayer::Update` 0043d8ed sets `+0xf04`).
        world.rebuild = core::array::from_fn(|slot| state.slots >> slot & 1 == 1);
        // The mailboxes a tick empties are never saved.
        world.epoch_attacks = 0;
        world.refiled = Default::default();
        assert!(!world.rebuild[0], "the world is no computer player");
        assert!(world.started || world.players.iter().all(Option::is_none), "none until started");
        assert_eq!(world.started, state.started, "the state as saved");
        assert!((0..PLAYER_COUNT_MAX).all(|at| world.players[at].is_some() == world.rebuild[at]));
    }
    read_pools(world, r, (write, version), &asked)?;
    // An original saved game's computer records, held until the first step (version 248).
    let mut failed = None;
    let next = &mut || r.u32().map_err(|error| failed = Some(error)).ok();
    let into = write.then_some(&mut world.computer_state.loaded);
    let loaded = if version < older::VERSION {
        older::held_states(next, before, into)
    } else {
        let older = version < older::DEFENSE_VERSION;
        let loaded = crate::computer::loaded::read_loaded(next, older, into);
        loaded.map(|loaded| (loaded, older_explorers::Asked::default()))
    };
    let (loaded, held_asked) = loaded.ok_or(failed.unwrap_or(LoadError::Malformed))?;
    if state.started && loaded != 0 {
        return Err(LoadError::Malformed);
    }
    let players = 0..u8::try_from(PLAYER_COUNT_MAX).expect("a few");
    if players.into_iter().any(|p| loaded >> p & 1 == 1 && world.player(p).is_none()) {
        return Err(LoadError::Shape);
    }
    if write {
        for (slot, pool) in world.personnel.iter_mut().enumerate() {
            held_asked.join(slot, pool);
        }
        let held = world.computer_state.loaded.iter().filter(|state| state.is_some()).count();
        assert_eq!(held, loaded.count_ones() as usize, "each held state as saved");
    }
    assert!(r.at <= r.bytes.len(), "read inside the save");
    Ok(())
}

/// The computer players' personnel: each one's pool, with the explorers `asked` for in an older
/// save, then the units no group took.
fn read_pools(
    world: &mut World<'_>,
    r: &mut Reader<'_>,
    (write, version): (bool, u32),
    asked: &crate::computer::older_explorers::Asked,
) -> Result<(), LoadError> {
    use crate::computer::{older_explorers, personnel::Pool};
    let before = version < older_explorers::VERSION;
    // The personnel pools (version 202).
    for slot in 0..PLAYER_COUNT_MAX {
        let mut failed = None;
        let next = &mut || r.u32().map_err(|e| failed = Some(e)).ok();
        let pool = if before {
            older_explorers::pool(next).and_then(|words| {
                let mut words = words.into_iter();
                Pool::read(&mut || words.next())
            })
        } else {
            Pool::read(next)
        };
        let mut pool = pool.ok_or(failed.unwrap_or(LoadError::Malformed))?;
        asked.join(slot, &mut pool);
        if write {
            world.personnel[slot] = pool;
        }
    }
    // The units no group took (version 286, `Pool::pending`).
    if version >= PENDING_VERSION {
        for slot in 0..PLAYER_COUNT_MAX {
            let count = r.u32()?;
            if count > u32::try_from(crate::computer::personnel::PENDING_MAX).expect("small") {
                return Err(LoadError::Malformed);
            }
            let mut ids = [0u32; crate::computer::personnel::PENDING_MAX];
            for id in ids.iter_mut().take(count as usize) {
                *id = r.u32()?;
            }
            let ids = &ids[..count as usize];
            if ids.windows(2).any(|w| w[0] >= w[1]) || ids.contains(&0) {
                return Err(LoadError::Malformed);
            }
            if write {
                world.personnel[slot].set_pending(ids.iter().copied());
                assert_eq!(world.personnel[slot].pending().len(), ids.len(), "each once");
            }
        }
    }
    assert!(r.at <= r.bytes.len(), "read inside the save");
    Ok(())
}

/// What triggers gave the players: whole-map sight, civilization points and the scenario
/// variables.
/// The path manager (`crate::paths`): its two timers, its history (count, then each entry's
/// unit, goal and time, newest first), its repeated requests (count, then each one's unit,
/// goal and count, in unit then goal order), and each unit with a search waiting and its
/// goal, in slot order. The searches themselves are not saved: loading asks for those paths again.
fn paths(w: &mut Writer<'_>, world: &World<'_>) {
    let manager = world.paths();
    w.put(&manager.scan_at.to_le_bytes());
    w.put(&manager.sweep_at.to_le_bytes());
    w.put(&u32::try_from(manager.history().len()).expect("bounded").to_le_bytes());
    // Newest first, as the original's deque holds them.
    for entry in manager.history().iter().rev() {
        w.put(&entry.unit.to_le_bytes());
        w.put(&entry.goal.0.to_le_bytes());
        w.put(&entry.goal.1.to_le_bytes());
        w.put(&entry.milliseconds.to_le_bytes());
    }
    w.put(&u32::try_from(manager.repeats().len()).expect("bounded").to_le_bytes());
    for repeat in manager.repeats() {
        w.put(&repeat.unit.to_le_bytes());
        w.put(&repeat.goal.0.to_le_bytes());
        w.put(&repeat.goal.1.to_le_bytes());
        w.put(&repeat.count.to_le_bytes());
    }
    let count = world.pending_paths(&mut |_, _| {});
    w.put(&count.to_le_bytes());
    let written = world.pending_paths(&mut |unit, (x, y)| {
        w.put(&unit.to_le_bytes());
        w.put(&x.to_le_bytes());
        w.put(&y.to_le_bytes());
    });
    assert_eq!(written, count, "the same units twice");
    // The computer players' lists of the units it gave up on (`crate::computer::swept`).
    world.swept.visit(&mut |word| w.put(&word.to_le_bytes()));
    assert!(crate::map::index(count) <= crate::paths::REQUESTS_MAX);
    assert!(manager.history().len() <= crate::paths::HISTORY_MAX);
}

/// The path manager as [`paths`] wrote it. A history out of time order, repeats out of order or
/// counted under two, a goal off the map or too many entries is malformed. Returns how many units
/// waited, which ask for their paths again (`World::reissue_paths`) once [`read_long_paths`] has
/// put back the paths the others walk.
fn read_paths(world: &mut World<'_>, r: &mut Reader<'_>, write: bool) -> Result<usize, LoadError> {
    let before = r.at;
    let timers = (r.u32()?, r.u32()?);
    let side = world.map().side();
    let goal = |r: &mut Reader<'_>| -> Result<(u16, u16), LoadError> {
        let (x, y) = (u16::from_le_bytes(r.take()?), u16::from_le_bytes(r.take()?));
        let on_map = u32::from(x) < side && u32::from(y) < side;
        if on_map { Ok((x, y)) } else { Err(LoadError::Malformed) }
    };
    // Read straight into the manager on the second pass, after the first has checked it all:
    // the history and the repeats are too large to gather on the stack.
    if write {
        world.paths.restore(timers);
    }
    let length = crate::map::index(r.u32()?);
    if length > crate::paths::HISTORY_MAX {
        return Err(LoadError::Malformed);
    }
    let mut newer = u32::MAX;
    for at in 0..length {
        let (unit, goal, milliseconds) = (r.u32()?, goal(r)?, r.u32()?);
        if milliseconds > newer {
            return Err(LoadError::Malformed);
        }
        newer = milliseconds;
        if write {
            let entry = crate::paths::Entry { unit, goal, milliseconds };
            world.paths.restore_history(length - 1 - at, entry);
        }
    }
    let repeats_length = crate::map::index(r.u32()?);
    if repeats_length > crate::paths::REPEATS_MAX {
        return Err(LoadError::Malformed);
    }
    let mut previous = None;
    for _ in 0..repeats_length {
        let (unit, goal, count) = (r.u32()?, goal(r)?, r.u32()?);
        let ordered = previous.is_none_or(|p| p < (unit, goal));
        if !ordered || count < 2 {
            return Err(LoadError::Malformed);
        }
        previous = Some((unit, goal));
        if write {
            world.paths.restore_repeat(crate::paths::Repeat { unit, goal, count });
        }
    }
    let count = crate::map::index(r.u32()?);
    if count > crate::paths::REQUESTS_MAX {
        return Err(LoadError::Malformed);
    }
    for at in 0..count {
        let waiting = (r.u32()?, goal(r)?);
        if write {
            world.paths.loaded[at] = waiting;
        }
    }
    // The computer players' lists: a count, then each entry's player and unit.
    let listed = crate::map::index(r.u32()?);
    if listed > crate::computer::swept::LISTED_MAX {
        return Err(LoadError::Malformed);
    }
    if write {
        world.swept.reset();
    }
    for _ in 0..listed {
        let (player, id) = (r.u32()?, r.u32()?);
        let player = u8::try_from(player).map_err(|_| LoadError::Malformed)?;
        if usize::from(player) >= PLAYER_COUNT_MAX {
            return Err(LoadError::Malformed);
        }
        if write {
            world.swept.push(player, id);
        }
    }
    // Two timers, four counts, then 12 bytes an entry and a repeat and 8 a request or a listed
    // unit.
    let width = 24 + 12 * length + 12 * repeats_length + 8 * count + 8 * listed;
    assert_eq!(r.at - before, width, "the width paths writes");
    if write {
        assert_eq!(world.paths.history().len(), length, "every entry restored");
        world.path.parked.fill(rts_engine::path::Parked::default());
        rebuild_derived(world);
    }
    assert!(length <= crate::paths::HISTORY_MAX && count <= crate::paths::REQUESTS_MAX);
    Ok(count)
}

/// What a load builds afresh instead of restoring, rebuilt in `world` as it stands: the tiles'
/// blocker counts, then the sub-sector graph, cut whole from what stands as
/// `EEWorld::SetUpGame` cuts it on loading (`crate::subsectors`), with no graph search waiting,
/// since none survives a save (`crate::routes`). Play keeps the graph by cutting sectors again
/// as things change, so the graph a load cuts may number, link and group its sub-sectors
/// otherwise, and route differently from then on, as in the original. A world compared with
/// one loaded from its save (`compare`) is rebuilt with this at the save. Each computer player is
/// also marked to rebuild its resource centers at its next think, as a load marks it
/// (`computer::State::rebuild`, 0043d8ed's `+0xf04`), and to list its forests again there, as
/// their numbers may change (`RestoreAfterLoad` 0048c977's `+0x187`, `computer::forests`); a
/// guard post's forest is taken again from its tile for the same reason (0047c6cc). The
/// players who share the population limit are counted again too (`World::count_for_shares`).
pub fn rebuild_derived(world: &mut World<'_>) {
    world.count_for_shares();
    for gatherers in world.gatherers.iter_mut() {
        gatherers.forests = crate::computer::forests::Forests::default();
    }
    let computers = &mut world.computer_state;
    computers.rebuild = core::array::from_fn(|slot| computers.players[slot].is_some());
    world.count_blockers();
    world.routes.reset();
    world.moves.requests = crate::cluster_paths::Requests::EMPTY;
    crate::computer::land_route::forget_query_ids(world);
    crate::computer::land_route::masks_as_loaded(world);
    // With no search waiting the node pool is scratch; it is cleared, so that a loaded world
    // and the world it was saved from hold the same pool, and every search after holds the
    // same nodes (`compare` compares them while a search waits).
    world.route_nodes.fill(crate::routes::Node::default());
    world.build_sub_sectors();
    crate::computer::area_groups::take_forests_again(world);
    assert!(world.graph.built, "the graph stands");
    assert!(world.routes().searches().is_empty(), "no graph search survives");
}

/// Each player's wonder powers (`game::wonders`).
fn read_wonder_powers(
    world: &mut World<'_>,
    r: &mut Reader<'_>,
    write: bool,
) -> Result<(), LoadError> {
    let mut powers = [crate::wonders::Powers::default(); PLAYER_COUNT_MAX];
    for power in &mut powers {
        let mut bytes = [0u8; crate::wonders::POWERS_BYTES];
        bytes[..1].copy_from_slice(&r.take::<1>()?);
        bytes[1..5].copy_from_slice(&r.take::<4>()?);
        bytes[5..9].copy_from_slice(&r.take::<4>()?);
        bytes[9..].copy_from_slice(&r.take::<3>()?);
        *power = crate::wonders::Powers::from_bytes(bytes).ok_or(LoadError::Malformed)?;
    }
    if write {
        world.wonder_powers = powers;
        assert_eq!(world.wonder_powers, powers, "the powers as saved");
    }
    assert!(r.at <= r.bytes.len(), "read inside the save");
    Ok(())
}

/// Each player's attack events (`game::player_events`).
fn read_events(world: &mut World<'_>, r: &mut Reader<'_>, write: bool) -> Result<(), LoadError> {
    for player in 0..u8::try_from(PLAYER_COUNT_MAX).expect("a few slots") {
        let count = r.u16()?;
        if usize::from(count) > crate::player_events::EVENTS_MAX {
            return Err(LoadError::Malformed);
        }
        if write {
            world.clear_events(player);
        }
        for _ in 0..count {
            let bytes = r.take::<{ crate::player_events::EVENT_BYTES }>()?;
            let event = crate::player_events::Event::from_bytes(&bytes);
            let event = event.ok_or(LoadError::Malformed)?;
            if write {
                world.put_back_event(player, event);
            }
        }
    }
    assert!(r.at <= r.bytes.len(), "read inside the save");
    Ok(())
}

fn read_trigger_marks(
    world: &mut World<'_>,
    r: &mut Reader<'_>,
    write: bool,
) -> Result<(), LoadError> {
    let sees_all = r.u32()?;
    let sight_off = r.u32()?;
    let mut points = [0i32; PLAYER_COUNT_MAX];
    for point in &mut points {
        *point = i32::from_le_bytes(r.take()?);
    }
    let mut variables = [[0i32; crate::world::VARIABLE_COUNT]; PLAYER_COUNT_MAX];
    for variable in variables.iter_mut().flatten() {
        *variable = i32::from_le_bytes(r.take()?);
    }
    let (sun, cycle) = (f32::from_bits(r.u32()?), u8::from_le_bytes(r.take()?));
    if !sun.is_finite() || cycle > 1 {
        return Err(LoadError::Malformed);
    }
    let (level, unused) = (u8::from_le_bytes(r.take()?), r.u32()?);
    let length = u32::from(u8::from_le_bytes(r.take()?));
    let chat = read_line_bytes(r, length)?;
    if sees_all >> PLAYER_COUNT_MAX != 0
        || sight_off >> PLAYER_COUNT_MAX != 0
        || level > 2
        || unused != 0
    {
        return Err(LoadError::Malformed);
    }
    assert!(sees_all >> PLAYER_COUNT_MAX == 0, "a bit per slot");
    if write {
        (world.sees_all, world.civilization_points) = (sees_all, points);
        world.sight_off = sight_off;
        world.handicap_level = level;
        assert_eq!(world.handicap_level, level, "the level as saved");
        world.variables = variables;
        (world.sun, world.day_cycle, world.chat) = (sun, cycle == 1, chat);
        assert_eq!(world.civilization_points, points, "the points as saved");
        assert_eq!(world.variables, variables, "the variables as saved");
    }
    assert!(r.at <= r.bytes.len(), "read inside the save");
    Ok(())
}

/// The repair sites (`crate::repair_sites`): a count, then each entry's owner and id, in order.
fn repair_sites(w: &mut Writer<'_>, world: &World<'_>) {
    let before = w.at;
    w.put(&u32::from(world.repair_sites.count).to_le_bytes());
    for (owner, id) in world.repair_sites.entries() {
        w.put(&[owner]);
        w.put(&id.to_le_bytes());
    }
    assert_eq!(w.at - before, 4 + 5 * usize::from(world.repair_sites.count), "every entry");
}

/// The groups in use (`crate::active_groups`): their count, then each one's slot, player,
/// formation byte, next rank and four rates' bits; then each player's sorted selection. The
/// members are the units naming the group, saved with them.
fn active_groups(w: &mut Writer<'_>, world: &World<'_>) {
    let slots = &world.moves.groups.slots;
    let live = u16::try_from(world.moves.groups.live()).expect("a bounded table");
    w.put(&live.to_le_bytes());
    for (slot, group) in slots.iter().enumerate().filter(|(_, g)| g.count > 0) {
        let slot = u16::try_from(slot).expect("a bounded table");
        w.put(&slot.to_le_bytes());
        w.put(&[group.player, u8::from(group.keep)]);
        put_group_word(w, group.next_rank);
        let rates = group.rates;
        let words = [
            rates.max_velocity,
            rates.acceleration,
            rates.max_angular_velocity,
            rates.angular_acceleration,
        ];
        words.iter().for_each(|r| w.put(&r.to_bits().to_le_bytes()));
    }
    // Each player's selection in its order, and its dirty flag (version 149).
    for player in 0..PLAYER_COUNT_MAX {
        let order = world.moves.selected.of(player);
        put_group_word(w, u16::try_from(order.len()).expect("a bounded selection"));
        order.iter().for_each(|id| w.put(&id.to_le_bytes()));
        w.put(&[u8::from(world.moves.selected.dirty[player])]);
    }
    // The unit each player views (version 222).
    world.moves.viewed.0.iter().for_each(|id| w.put(&id.to_le_bytes()));
    assert!(usize::from(live) <= crate::active_groups::GROUPS_MAX, "a bounded table");
    assert!(slots.len() <= usize::from(u16::MAX) + 1, "a slot fits two bytes (version 264)");
}

/// The byte that says a unit has no formation slot.
const NO_SLOT: u8 = u8::MAX;
/// The byte before a group's word that takes two: no older save holds it, since a group had at
/// most 252 members before version 313.
const LONG_GROUP: u8 = 254;
const _: () = assert!(LONG_GROUP < NO_SLOT, "a mark apart from none");

/// Writes a count, rank or slot of a selection or a group ([`group_word`]).
fn put_group_word(w: &mut Writer<'_>, word: u16) {
    let before = w.at;
    match u8::try_from(word) {
        Ok(byte) if byte < LONG_GROUP => w.put(&[byte]),
        _ => {
            w.put(&[LONG_GROUP]);
            w.put(&word.to_le_bytes());
        }
    }
    assert!(usize::from(word) <= crate::group_move::MEMBERS_MAX, "within a selection");
    assert!(w.at - before == 1 || w.at - before == 3, "a byte, or the mark and two");
}

/// A count, rank or slot of a selection or a group: a byte below [`LONG_GROUP`], or that mark
/// and two bytes (version 313), refused past a selection.
fn group_word(r: &mut Reader<'_>) -> Result<u16, LoadError> {
    let byte = u8::from_le_bytes(r.take()?);
    group_word_after(r, byte)
}

/// [`group_word`] with its first byte read.
fn group_word_after(r: &mut Reader<'_>, byte: u8) -> Result<u16, LoadError> {
    if byte < LONG_GROUP {
        return Ok(u16::from(byte));
    }
    if byte != LONG_GROUP {
        return Err(LoadError::Malformed);
    }
    let word = u16::from_le_bytes(r.take()?);
    let long = word >= u16::from(LONG_GROUP) && r.version() >= 313;
    if !long || usize::from(word) > crate::group_move::MEMBERS_MAX {
        return Err(LoadError::Malformed);
    }
    assert!(usize::from(word) <= crate::group_move::MEMBERS_MAX, "within a selection");
    assert!(word >= u16::from(LONG_GROUP), "one byte would not hold it");
    Ok(word)
}

/// Reads [`active_groups`] (version 137): a slot past the table or repeated, a player past the
/// slots, a rank past a selection, a rate not a number at or above 0, or a selection past its
/// bound is refused. The members are counted from the units after.
fn read_active_groups(
    world: &mut World<'_>,
    r: &mut Reader<'_>,
    write: bool,
) -> Result<(), LoadError> {
    use crate::active_groups::{GROUPS_MAX, Group, Groups, MEMBERS_MAX, Rates};
    let before = r.at;
    let live = usize::from(u16::from_le_bytes(r.take()?));
    if live > GROUPS_MAX {
        return Err(LoadError::Malformed);
    }
    let mut groups = Groups::EMPTY;
    for _ in 0..live {
        let slot = usize::from(u16::from_le_bytes(r.take()?));
        let [player, keep] = r.take::<2>()?;
        let next_rank = group_word(r)?;
        let taken = slot < GROUPS_MAX && groups.slots[slot].count > 0;
        if slot >= GROUPS_MAX || taken || usize::from(player) >= PLAYER_COUNT_MAX {
            return Err(LoadError::Malformed);
        }
        if keep > 1 || usize::from(next_rank) > MEMBERS_MAX {
            return Err(LoadError::Malformed);
        }
        let (max_velocity, acceleration) = (r.f32()?, r.f32()?);
        let (max_angular_velocity, angular_acceleration) = (r.f32()?, r.f32()?);
        let rates =
            Rates { max_velocity, acceleration, max_angular_velocity, angular_acceleration };
        if !rates.valid() {
            return Err(LoadError::Malformed);
        }
        // A count of one marks the slot read; the units' count replaces it.
        groups.slots[slot] = Group {
            player,
            keep: keep == 1,
            count: 1,
            next_rank,
            rates,
            // A game is saved between ticks, when no group waits or is finished, and none counts a
            // member replaced.
            waiting: false,
            replaced: false,
            finished: false,
        };
    }
    assert_eq!(groups.live(), live, "every group read");
    assert!(r.at - before >= 2 + 21 * live, "the count, then 21 bytes a group or more");
    let mut selected = crate::selection_order::Selected::EMPTY;
    for player in 0..PLAYER_COUNT_MAX {
        let count = group_word(r)?;
        if usize::from(count) > MEMBERS_MAX {
            return Err(LoadError::Malformed);
        }
        for at in 0..usize::from(count) {
            selected.order[player][at] = r.u32()?;
        }
        selected.count[player] = count;
        let [dirty] = r.take::<1>()?;
        if dirty > 1 {
            return Err(LoadError::Malformed);
        }
        selected.dirty[player] = dirty == 1;
    }
    let mut viewed = crate::viewed::Viewed::EMPTY;
    for id in &mut viewed.0 {
        *id = r.u32()?;
    }
    let members: usize = selected.count.iter().map(|c| usize::from(*c)).sum();
    let least = 2 + 21 * live + 6 * PLAYER_COUNT_MAX + 4 * members;
    assert!(r.at - before >= least, "every list");
    if write {
        world.moves.groups = groups;
        world.moves.selected = selected;
        world.moves.viewed = viewed;
        world.group_references();
    }
    Ok(())
}

/// The formation objects (`crate::formation_objects`, version 160): the count of those in use,
/// each one's index, type, arms and facing; then the selections', the saved groups' and the
/// active groups' objects, and the saved group each selection came from.
fn formation_objects(w: &mut Writer<'_>, objects: &crate::formation_objects::Objects) {
    let start = w.at;
    let used = objects.objects.iter().filter(|o| o.used()).count();
    w.put(&u16::try_from(used).expect("a bounded table").to_le_bytes());
    for (at, object) in objects.objects.iter().enumerate().filter(|(_, o)| o.used()) {
        w.put(&u16::try_from(at).expect("a bounded table").to_le_bytes());
        w.put(&[object.formation]);
        object.arms.iter().for_each(|a| w.put(&a.to_bits().to_le_bytes()));
        w.put(&object.yaw.to_bits().to_le_bytes());
    }
    let holders = objects.saved.iter().flatten().chain(&objects.groups);
    for holder in objects.selection.iter().chain(holders) {
        w.put(&holder.to_le_bytes());
    }
    objects.last_saved.iter().for_each(|g| w.put(&[*g]));
    assert!(w.at - start == formation_bytes(used), "its bytes");
    assert!(used <= crate::formation_objects::OBJECTS_MAX, "a bounded table");
}

/// The bytes [`formation_objects`] writes for `used` objects.
fn formation_bytes(used: usize) -> usize {
    use crate::formation_objects::SAVED_GROUPS;
    let holders = PLAYER_COUNT_MAX * (1 + SAVED_GROUPS) + crate::active_groups::GROUPS_MAX;
    2 + used * (2 + 1 + 16 + 4) + 2 * holders + PLAYER_COUNT_MAX
}

/// Reads [`formation_objects`]: an index past the table or repeated, an object not a formation
/// or not finite, a holder naming no object, or a saved group past the twenty is refused. Then
/// the groups ([`read_active_groups`]).
fn read_formations(
    world: &mut World<'_>,
    r: &mut Reader<'_>,
    write: bool,
) -> Result<(), LoadError> {
    use crate::formation_objects::{OBJECTS_MAX, Objects};
    let mut objects = Objects::EMPTY;
    let used = usize::from(u16::from_le_bytes(r.take()?));
    if used > OBJECTS_MAX {
        return Err(LoadError::Malformed);
    }
    for _ in 0..used {
        let at = usize::from(u16::from_le_bytes(r.take()?));
        let [formation] = r.take::<1>()?;
        let arms = [r.f32()?, r.f32()?, r.f32()?, r.f32()?];
        let yaw = r.f32()?;
        let Some(object) = objects.objects.get_mut(at).filter(|o| !o.used()) else {
            return Err(LoadError::Malformed);
        };
        (object.formation, object.arms, object.yaw) = (formation, arms, yaw);
        if !object.used() {
            return Err(LoadError::Malformed);
        }
    }
    for holder in &mut objects.selection {
        *holder = u16::from_le_bytes(r.take()?);
    }
    for holder in objects.saved.iter_mut().flatten().chain(&mut objects.groups) {
        *holder = u16::from_le_bytes(r.take()?);
    }
    objects.last_saved = r.take()?;
    if !objects.valid() {
        return Err(LoadError::Malformed);
    }
    assert!(objects.valid(), "checked");
    if write {
        world.moves.formations = objects;
        assert_eq!(world.moves.formations, objects, "as saved");
    }
    // The groups follow (version 137).
    read_active_groups(world, r, write)
}

/// Reads [`repair_sites`]: more entries than the bound, an owner outside the slots, or an id
/// repeated in one player's list is refused.
fn read_repair_sites(
    world: &mut World<'_>,
    r: &mut Reader<'_>,
    write: bool,
) -> Result<(), LoadError> {
    use crate::repair_sites::REPAIR_SITES_MAX;
    let count = r.u32()?;
    if count > u32::try_from(REPAIR_SITES_MAX).expect("small") {
        return Err(LoadError::Malformed);
    }
    // The entries are checked where they lie in the file: a list of them would be 40 KB of the
    // main thread's stack.
    let end = r.at + REPAIR_SITE_BYTES * crate::map::index(count);
    let entries = r.bytes.get(r.at..end).ok_or(LoadError::Truncated)?;
    r.at = end;
    let entry = |at: usize| &entries[at * REPAIR_SITE_BYTES..(at + 1) * REPAIR_SITE_BYTES];
    for at in 0..crate::map::index(count) {
        let held = (0..at).any(|before| entry(before) == entry(at));
        if held || usize::from(entry(at)[0]) >= PLAYER_COUNT_MAX {
            return Err(LoadError::Malformed);
        }
    }
    if write {
        world.repair_sites.refill(entries.chunks_exact(REPAIR_SITE_BYTES).map(|entry| {
            let id = entry[1..].try_into().expect("four bytes");
            (entry[0], u32::from_le_bytes(id))
        }));
        assert_eq!(u32::from(world.repair_sites.count), count, "every site");
    }
    Ok(())
}

/// A repair site's bytes: its owner and its unit's id.
const REPAIR_SITE_BYTES: usize = 5;

/// The build queues' spill (`crate::build_spill`, version 134): a count, then each entry's
/// unit and site, in order.
fn build_spill(w: &mut Writer<'_>, world: &World<'_>) {
    let before = w.at;
    w.put(&u32::from(world.build_spill.count).to_le_bytes());
    for (unit, site) in world.build_spill.entries() {
        w.put(&unit.to_le_bytes());
        w.put(&site.to_le_bytes());
    }
    assert_eq!(w.at - before, 4 + 8 * usize::from(world.build_spill.count), "every entry");
}

/// Reads the repair sites, then the build queues' spill.
fn read_sites(world: &mut World<'_>, r: &mut Reader<'_>, write: bool) -> Result<(), LoadError> {
    let before = r.at;
    read_repair_sites(world, r, write)?;
    read_build_spill(world, r, write)?;
    assert!(r.at >= before + 8, "two counts at least");
    Ok(())
}

/// Reads [`build_spill`]: more entries than the bound are refused.
fn read_build_spill(
    world: &mut World<'_>,
    r: &mut Reader<'_>,
    write: bool,
) -> Result<(), LoadError> {
    use crate::build_spill::{BUILD_SPILL_MAX, BuildSpill};
    let count = r.u32()?;
    if count > u32::try_from(BUILD_SPILL_MAX).expect("small") {
        return Err(LoadError::Malformed);
    }
    let mut spill = BuildSpill::EMPTY;
    spill.count = u16::try_from(count).expect("under the bound");
    for at in 0..usize::from(spill.count) {
        spill.units[at] = r.u32()?;
        spill.sites[at] = r.u32()?;
    }
    if !spill.valid() {
        return Err(LoadError::Malformed);
    }
    if write {
        world.build_spill = spill;
        assert_eq!(world.build_spill, spill, "the spill as saved");
    }
    assert!(usize::from(spill.count) <= BUILD_SPILL_MAX, "bounded");
    Ok(())
}

/// The game variant's factors and each player's starting epoch, highest epoch and wonder gap,
/// as [`read_variant`] reads them.
fn variant_and_trees(w: &mut Writer<'_>, world: &World<'_>) {
    let variant = world.variant;
    variant.factors().iter().for_each(|f| w.put(&f.to_bits().to_le_bytes()));
    w.put(&variant.bonus_set.to_le_bytes());
    w.put(&variant.building_morale_bonus.to_le_bytes());
    for (factor, set) in variant.unit_set_factors.iter().zip(variant.unit_sets) {
        w.put(&factor.to_bits().to_le_bytes());
        w.put(&set.to_le_bytes());
    }
    for epochs in [&world.starting_epochs, &world.highest_epochs, &world.wonder_gaps] {
        assert!(epochs.iter().all(|e| *e <= crate::techs::EPOCH_COUNT), "epochs or a gap");
        epochs.chunks(8).for_each(|part| w.put(part));
    }
    tech_nodes(w, world);
    assert!(variant.is_sane(), "a variant play could set");
}

/// The game variant's factors (`crate::variant`) and each player's starting epoch, highest
/// epoch and wonder gap.
fn read_variant(world: &mut World<'_>, r: &mut Reader<'_>, write: bool) -> Result<(), LoadError> {
    let mut factors = [0f32; 5];
    for factor in &mut factors {
        *factor = r.f32()?;
    }
    let (bonus_set, morale) = (i32::from_le_bytes(r.take()?), i32::from_le_bytes(r.take()?));
    let mut unit_set_factors = [0f32; crate::variant::UNIT_SET_PAIRS];
    let mut unit_sets = [0i32; crate::variant::UNIT_SET_PAIRS];
    for (factor, set) in unit_set_factors.iter_mut().zip(&mut unit_sets) {
        (*factor, *set) = (r.f32()?, i32::from_le_bytes(r.take()?));
    }
    let epochs: [u8; PLAYER_COUNT_MAX] = r.take()?;
    let highest: [u8; PLAYER_COUNT_MAX] = r.take()?;
    let gaps: [u8; PLAYER_COUNT_MAX] = r.take()?;
    let variant = crate::variant::Variant {
        delivered_factor: factors[0],
        epoch_factor: factors[1],
        epoch_factor_same_epoch: factors[2],
        epoch_factor_one_epoch_apart: factors[3],
        bonus_set_factor: factors[4],
        bonus_set,
        building_morale_bonus: morale,
        unit_set_factors,
        unit_sets,
    };
    let epoch = |e: &u8| *e < crate::techs::EPOCH_COUNT;
    if !variant.is_sane() || !epochs.iter().all(epoch) || !highest.iter().all(epoch) {
        return Err(LoadError::Malformed);
    }
    if gaps.iter().any(|g| *g > crate::techs::EPOCH_COUNT) {
        return Err(LoadError::Malformed);
    }
    assert!(variant.is_sane(), "a variant play could set");
    if write {
        (world.variant, world.starting_epochs) = (variant, epochs);
        (world.highest_epochs, world.wonder_gaps) = (highest, gaps);
        assert_eq!(world.starting_epochs, epochs, "the epochs as saved");
        assert_eq!(world.highest_epochs, highest, "the caps as saved");
    }
    assert!(r.at <= r.bytes.len(), "read inside the save");
    Ok(())
}

/// The game's settings: the population limit and bonuses, disabled and obsolete techs, editor
/// techs and the players' conversion and elevation factors.
fn read_settings(world: &mut World<'_>, r: &mut Reader<'_>, write: bool) -> Result<(), LoadError> {
    let limit = r.u32()?;
    let [given, start, end] = r.take::<3>()?;
    let epochs = crate::techs::EPOCH_COUNT;
    if given > 1 || start >= epochs || end >= epochs || (given == 0 && (start, end) != (0, 0)) {
        return Err(LoadError::Malformed);
    }
    let game_epochs = (given == 1).then_some((start, end));
    let mut bonuses = [[0i32; PLAYER_COUNT_MAX]; 2];
    for bonus in bonuses.iter_mut().flatten() {
        *bonus = i32::from_le_bytes(r.take()?);
    }
    let [bonuses, tech_bonuses] = bonuses;
    let mut disabled = [[0u64; RESEARCHED_WORDS]; PLAYER_COUNT_MAX];
    let mut obsolete = [[0u64; RESEARCHED_WORDS]; PLAYER_COUNT_MAX];
    let mut opened = [[0u64; RESEARCHED_WORDS]; PLAYER_COUNT_MAX];
    let mut shut = [[0u64; RESEARCHED_WORDS]; PLAYER_COUNT_MAX];
    let words = disabled.iter_mut().chain(obsolete.iter_mut()).chain(opened.iter_mut());
    let words = words.chain(shut.iter_mut());
    for word in words.flatten() {
        *word = u64::from_le_bytes(r.take()?);
    }
    let mut editor_techs = [false; PLAYER_COUNT_MAX];
    for open in &mut editor_techs {
        *open = r.bool()?;
    }
    let mut factors = [[0f32; PLAYER_COUNT_MAX]; 2];
    for factor in factors.iter_mut().flatten() {
        *factor = r.f32()?;
    }
    let mut wars = [crate::war::War::default(); PLAYER_COUNT_MAX];
    for war in &mut wars {
        *war = crate::war::War::from_words([r.u32()?, r.u32()?]).ok_or(LoadError::Malformed)?;
    }
    for tally in wars.iter_mut().flat_map(|war| war.damage_by.iter_mut()) {
        *tally = i32::from_le_bytes(r.take()?);
    }
    let mut toggles = [0u8; PLAYER_COUNT_MAX];
    toggles.copy_from_slice(&r.take::<PLAYER_COUNT_MAX>()?);
    let mut targets = [None; PLAYER_COUNT_MAX];
    for target in &mut targets {
        let value = r.u32()?;
        *target = (value != u32::MAX).then_some(value);
    }
    // A target stands for a cap, so it needs a limit, and the world's slot has none.
    if targets[0].is_some()
        || (limit == crate::units::NO_LIMIT && targets.iter().any(Option::is_some))
    {
        return Err(LoadError::Malformed);
    }
    if write {
        world.population_target = targets;
        world.population_limit = limit;
        world.game_epochs = game_epochs;
        world.ai_toggles = toggles;
        assert_eq!(world.ai_toggles, toggles, "the toggles as saved");
        (world.conversion_susceptibility, world.elevation_bonus) = (factors[0], factors[1]);
        world.wars = wars;
        (world.population_bonus, world.population_tech_bonus) = (bonuses, tech_bonuses);
        world.disabled = disabled;
        world.obsolete = obsolete;
        world.opened = opened;
        world.shut = shut;
        world.editor_techs = editor_techs;
        assert_eq!(world.population_bonus, bonuses, "the bonuses as saved");
        assert_eq!(world.population_target, targets, "the targets as saved");
    }
    assert!(r.at <= r.bytes.len(), "read inside the save");
    assert!(!write || world.population_limit == limit, "the limit as saved");
    Ok(())
}

/// The projectiles in flight.
/// The shots in flight, in launch order, each with its stamp on the active list: never 0, at
/// most the last given (`activations`), and ascending.
fn read_shots(
    world: &mut World<'_>,
    r: &mut Reader<'_>,
    (write, version): (bool, u32),
    activations: u32,
) -> Result<(), LoadError> {
    let count = r.u32()?;
    let mut last = 0u32;
    if crate::map::index(count) > crate::shots::SHOTS_MAX {
        return Err(LoadError::Malformed);
    }
    for at in 0..crate::map::index(count) {
        let shot = read_shot(world, r, (write, version), false)?;
        if shot.activation <= last || shot.activation > activations {
            return Err(LoadError::Malformed);
        }
        last = shot.activation;
        if write {
            world.shots[at] = shot;
        }
    }
    if write {
        world.shot_count = crate::map::index(count);
    }
    read_remains(world, r, (write, version))?;
    if write {
        // The newest on its tile until its own stamp is read (`read_stamps`).
        let projectiles = world.shot_count + world.remains().len();
        (0..projectiles).for_each(|at| world.set_projectile_stamp(at, u32::MAX));
    }
    assert!(!write || world.shot_count == crate::map::index(count));
    assert!(r.at <= r.bytes.len());
    assert!(crate::map::index(count) <= crate::shots::SHOTS_MAX);
    Ok(())
}

/// One shot ([`shot`]); `landed`, the shot a remains keeps, holds no place on either list.
fn read_shot(
    world: &World<'_>,
    r: &mut Reader<'_>,
    (write, version): (bool, u32),
    landed: bool,
) -> Result<crate::shots::Shot, LoadError> {
    let (id, target, due, launched) = (r.u32()?, r.u32()?, r.u32()?, r.u32()?);
    let (x, y) = (r.f32()?, r.f32()?);
    let point = (r.f32()?, r.f32()?);
    let activation = r.u32()?;
    if !point.0.is_finite() || !point.1.is_finite() || launched > due {
        return Err(LoadError::Malformed);
    }
    let (owner, class) = (u8::from_le_bytes(r.take()?), u16::from_le_bytes(r.take()?));
    let z = r.f32()?;
    let (own, projectile) = (r.u32()?, u16::from_le_bytes(r.take()?));
    let war = u8::from_le_bytes(r.take()?);
    if war > crate::shots::WAR_LAUNCHED | crate::shots::WAR_CROSSED {
        return Err(LoadError::Malformed);
    }
    let list_place =
        if landed { u16::from_le_bytes(r.take()?) } else { read_list_place(world, r, write)? };
    if landed && (list_place != 0 || activation != 0 || war != 0) {
        return Err(LoadError::Malformed);
    }
    if usize::from(class) >= world.rules.classes.len() || usize::from(owner) >= PLAYER_COUNT_MAX {
        return Err(LoadError::Malformed);
    }
    if usize::from(projectile) >= world.rules.classes.len() {
        return Err(LoadError::Malformed);
    }
    let missile = read_missile(r)?;
    let ballistic = read_ballistic(r, version)?;
    if missile.is_some() && ballistic.is_some() {
        return Err(LoadError::Malformed);
    }
    let kept = if version < SHOTS_VERSION { crate::shots::Kept::default() } else { read_kept(r)? };
    let mut rebuilt_at = NOT_REBUILT;
    if version >= 316 {
        rebuilt_at = (u16::from_le_bytes(r.take()?), u16::from_le_bytes(r.take()?));
    }
    let rebuilt_at = (rebuilt_at != NOT_REBUILT).then_some(rebuilt_at);
    let side = world.map.side();
    if rebuilt_at.is_some_and(|(x, y)| u32::from(x) >= side || u32::from(y) >= side) {
        return Err(LoadError::Malformed);
    }
    let made_graphic = if version < MADE_GRAPHIC_VERSION { 0 } else { r.i32()? };
    let graphics = world.rules.catalog.graphics.len();
    if made_graphic != 0 && usize::try_from(made_graphic).map_or(true, |g| g >= graphics) {
        return Err(LoadError::Malformed);
    }
    let gone_high = version >= GONE_HIGH_VERSION && r.bool()?;
    let source = crate::shots::Source { id, owner, class, x, y, z, rebuilt_at, gone_high };
    let shot = crate::shots::Shot {
        id: own,
        projectile,
        source,
        target,
        due,
        launched,
        point,
        activation,
        missile,
        ballistic,
        war,
        list_place,
        made_graphic,
        kept,
    };
    assert!(shot.missile.is_none() || shot.ballistic.is_none(), "one flight");
    assert!(!landed || shot.list_place == 0, "a landed shot holds no place");
    Ok(shot)
}

/// A shot's [`crate::shots::Kept`] (version 288).
fn read_kept(r: &mut Reader<'_>) -> Result<crate::shots::Kept, LoadError> {
    let before = r.at;
    let bob_phase = r.f32()?;
    let goal_tile = (r.i32()?, r.i32()?);
    let ground = [r.f32()?, r.f32()?, r.f32()?];
    let kills = u16::from_le_bytes(r.take()?);
    let speed = r.f32()?;
    if !bob_phase.is_finite() || ground.iter().any(|v| !v.is_finite()) || !speed.is_finite() {
        return Err(LoadError::Malformed);
    }
    assert_eq!(r.at - before, KEPT_BYTES, "every kept field");
    Ok(crate::shots::Kept { bob_phase, goal_tile, ground, kills, speed })
}

/// The ground shots' remains (version 184, `crate::remains`), oldest first.
fn read_remains(
    world: &mut World<'_>,
    r: &mut Reader<'_>,
    (write, version): (bool, u32),
) -> Result<(), LoadError> {
    let count = r.u32()?;
    if crate::map::index(count) > crate::remains::REMAINS_MAX {
        return Err(LoadError::Malformed);
    }
    for at in 0..crate::map::index(count) {
        let mut words = [0u32; crate::remains::REMAINS_WORDS];
        for word in &mut words {
            *word = r.u32()?;
        }
        let remains = crate::remains::Remains::from_words(words).ok_or(LoadError::Malformed)?;
        let list_place = read_list_place(world, r, write)?;
        let activation = r.u32()?;
        let landed = if version < SHOTS_VERSION {
            crate::shots::Shot::default()
        } else {
            read_shot(world, r, (write, version), true)?
        };
        let remains = crate::remains::Remains { list_place, activation, landed, ..remains };
        if usize::from(remains.class) >= world.rules.classes.len()
            || usize::from(remains.owner) >= PLAYER_COUNT_MAX
        {
            return Err(LoadError::Malformed);
        }
        if write {
            world.remains[at] = remains;
        }
    }
    if write {
        world.remains_count = crate::map::index(count);
    }
    assert!(!write || world.remains_count <= crate::remains::REMAINS_MAX);
    assert!(r.at <= r.bytes.len());
    Ok(())
}

/// A projectile's place on the world's list and 1, or 0 for none (version 206,
/// `crate::unit_list`): a place the list read holds.
fn read_list_place(world: &World<'_>, r: &mut Reader<'_>, write: bool) -> Result<u16, LoadError> {
    let list_place = u16::from_le_bytes(r.take()?);
    if usize::from(list_place) > crate::unit_list::PROJECTILE_PLACES {
        return Err(LoadError::Malformed);
    }
    let slot = crate::units::UNIT_COUNT_MAX + u32::from(list_place);
    let listed = r.checks().place_listed(list_place);
    if !listed || write && list_place > 0 && !world.unit_list.is_linked(slot - 1) {
        return Err(LoadError::Malformed);
    }
    assert!(usize::from(list_place) <= crate::unit_list::PROJECTILE_PLACES, "a place or none");
    Ok(list_place)
}

/// A shot's missile flight (version 149), if it has one (`crate::missiles::Missile::words`).
fn read_missile(r: &mut Reader<'_>) -> Result<Option<crate::missiles::Missile>, LoadError> {
    let before = r.at;
    let flag = u8::from_le_bytes(r.take()?);
    if flag > 1 {
        return Err(LoadError::Malformed);
    }
    if flag == 0 {
        return Ok(None);
    }
    let mut words = [0u32; crate::missiles::MISSILE_WORDS];
    for word in &mut words {
        *word = r.u32()?;
    }
    let missile = crate::missiles::Missile::from_words(words).ok_or(LoadError::Malformed)?;
    assert!(missile.speed.is_finite(), "checked by the words");
    assert_eq!(r.at - before, 1 + 4 * crate::missiles::MISSILE_WORDS, "the flag and the words");
    Ok(Some(missile))
}

/// A shot's ballistic flight (version 104), if it has one (`crate::ballistic::Ballistic::words`).
fn read_ballistic(
    r: &mut Reader<'_>,
    version: u32,
) -> Result<Option<crate::ballistic::Ballistic>, LoadError> {
    let before = r.at;
    let flag = u8::from_le_bytes(r.take()?);
    if flag > 1 {
        return Err(LoadError::Malformed);
    }
    if flag == 0 {
        return Ok(None);
    }
    let mut words = [0u32; crate::ballistic::BALLISTIC_WORDS];
    // The transformation and not only the place since version 270.
    let count = if version < 270 { 14 } else { words.len() };
    for word in &mut words[..count] {
        *word = r.u32()?;
    }
    let flight = if version < 270 {
        crate::ballistic::Ballistic::from_old_words(core::array::from_fn(|at| words[at]))
    } else {
        crate::ballistic::Ballistic::from_words(words)
    };
    let flight = flight.ok_or(LoadError::Malformed)?;
    assert!(flight.elapsed_milliseconds >= 0, "checked as it was read");
    assert_eq!(r.at - before, 1 + 4 * count, "the flag and the words");
    Ok(Some(flight))
}

fn read_players(world: &mut World<'_>, r: &mut Reader<'_>, write: bool) -> Result<(), LoadError> {
    for player in 0..PLAYER_COUNT_MAX {
        let start = r.at;
        let present = r.bool()?;
        let flags = u8::from_le_bytes(r.take()?);
        if flags >= crate::world::FLAGS_END {
            return Err(LoadError::Malformed);
        }
        let mut stockpile = [0i32; STOCKPILE_SLOTS];
        for slot in &mut stockpile {
            *slot = i32::from_le_bytes(r.take()?);
        }
        let mut researched = [0u64; RESEARCHED_WORDS];
        for word in &mut researched {
            *word = u64::from_le_bytes(r.take()?);
        }
        let (enemies, epoch) = (r.u32()?, u8::from_le_bytes(r.take()?));
        let mut epoch_progress = [0u8; crate::techs::EPOCH_COUNT as usize];
        for progress in &mut epoch_progress {
            *progress = u8::from_le_bytes(r.take()?);
        }
        // The fixed head: two bytes, the stockpile, the researched words, the enemies, the
        // epoch and its progress.
        let head = 2 + 4 * STOCKPILE_SLOTS + 8 * RESEARCHED_WORDS + 5 + epoch_progress.len();
        assert_eq!(r.at - start, head, "the player's head at its width");
        let statistics = read_statistics(r)?;
        let mut tributes =
            [[0i32; crate::player_records::TRIBUTE_COLUMNS]; crate::player_records::TRIBUTE_ROWS];
        for cell in tributes.iter_mut().flatten() {
            *cell = i32::from_le_bytes(r.take()?);
        }
        let out_milliseconds = r.u32()?;
        let interface_graphic = i32::from_le_bytes(r.take()?);
        let serial = r.u32()?;
        let cells = crate::player_records::TRIBUTE_COLUMNS * crate::player_records::TRIBUTE_ROWS;
        assert!(r.at - start >= head + 4 * cells + 12, "the tributes, out time and serial follow");
        if present != world.player(u8::try_from(player).expect("small")).is_some() {
            return Err(LoadError::Shape);
        }
        // The tech tree's epochs run 0 to 13; a save with another is damaged.
        if epoch >= crate::techs::EPOCH_COUNT {
            return Err(LoadError::Malformed);
        }
        if write {
            world.load_player(
                u8::try_from(player).expect("small"),
                flags,
                stockpile,
                researched,
                enemies,
                (epoch, epoch_progress),
            );
            let state = world.player_state_mut(u8::try_from(player).expect("small"));
            state.statistics = statistics;
            state.tributes = tributes;
            state.out_milliseconds = out_milliseconds;
            state.interface_graphic = interface_graphic;
            world.serials[player] = serial;
        }
    }
    assert!(r.at <= r.bytes.len());
    Ok(())
}

/// A player's statistics as [`save`] writes them: each row's latest and highest, the flagged
/// rows' rises, and the epoch's pairs.
fn read_statistics(r: &mut Reader<'_>) -> Result<crate::statistics::Statistics, LoadError> {
    let mut statistics = crate::statistics::Statistics::EMPTY;
    let words = statistics.last.iter_mut().chain(statistics.highest.iter_mut());
    for value in words.chain(statistics.increases.iter_mut()) {
        *value = r.u32()?;
    }
    if statistics.last.iter().zip(&statistics.highest).any(|(last, high)| last > high) {
        return Err(LoadError::Malformed);
    }
    let samples = u8::from_le_bytes(r.take()?);
    if samples == 0 || usize::from(samples) > crate::statistics::EPOCH_SAMPLES_MAX {
        return Err(LoadError::Malformed);
    }
    statistics.epoch_samples = samples;
    for sample in &mut statistics.epochs[..usize::from(samples)] {
        *sample = crate::statistics::Sample { value: r.u32()?, milliseconds: r.u32()? };
    }
    assert!(!statistics.epoch_history().is_empty(), "a cleared row holds a pair");
    assert!(statistics.last.iter().zip(&statistics.highest).all(|(last, high)| last <= high));
    Ok(statistics)
}

fn read_pending(world: &mut World<'_>, r: &mut Reader<'_>, write: bool) -> Result<(), LoadError> {
    assert!(!write || world.pending_commands().is_empty(), "load emptied the queue");
    let count = r.u32()?;
    if crate::map::index(count) > crate::command::PENDING_COMMANDS_MAX {
        return Err(LoadError::Malformed);
    }
    for _ in 0..count {
        let (tick, player, sequence) = (r.u32()?, u8::from_le_bytes(r.take()?), r.u32()?);
        r.checks().command((tick, player, sequence))?;
        let tag = u8::from_le_bytes(r.take()?);
        let (a, b, c) = (r.u32()?, r.u32()?, r.u32()?);
        let half = |v: u32| u16::try_from(v).map_err(|_| LoadError::Malformed);
        let action = match tag {
            0 => Action::Resign,
            1 => Action::Move { unit: a, goal: (half(b)?, half(c)?) },
            2 => Action::Attack { unit: a, target: b },
            3 => Action::Train { building: a, class: half(b)? },
            4 => Action::Research { building: a, tech: i32::from_ne_bytes(b.to_ne_bytes()) },
            5 => Action::Build {
                unit: a,
                class: half(b)?,
                tile: (half(c >> 16)?, half(c & 0xffff)?),
            },
            6 => Action::Construct { unit: a, target: b },
            7 => Action::Gather { unit: a, target: b },
            8 => Action::SetStance {
                other: u8::try_from(a).map_err(|_| LoadError::Malformed)?,
                war: match b {
                    0 => false,
                    1 => true,
                    _ => return Err(LoadError::Malformed),
                },
            },
            CHAT_TAG => Action::Chat { line: read_line_bytes(r, a)? },
            12 => Action::CastOn {
                unit: a,
                tech: i32::from_ne_bytes(b.to_ne_bytes()),
                target: c,
                tile: (u16::from_le_bytes(r.take()?), u16::from_le_bytes(r.take()?)),
            },
            GROUP_MOVE_TAG => {
                let (yaw, settings) = (r.u32()?, u16::from_le_bytes(r.take()?));
                Action::GroupMove { unit: a, x: b, y: c, yaw, settings }
            }
            MEMBER_TAG => {
                let (order, marks) = (u8::from_le_bytes(r.take()?), u8::from_le_bytes(r.take()?));
                Action::Member { order, unit: a, a: b, b: c, marks }
            }
            BUILD_WALL_TAG => {
                let (tech, marks) = (r.u32()?, u8::from_le_bytes(r.take()?));
                Action::BuildWall {
                    unit: a,
                    start: (half(b >> 16)?, half(b & 0xffff)?),
                    end: (half(c >> 16)?, half(c & 0xffff)?),
                    tech: i32::from_ne_bytes(tech.to_ne_bytes()),
                    marks,
                }
            }
            CIVILIZATION_PURCHASE_TAG | CIVILIZATION_REQUEST_TAG => {
                read_purchase(r, tag, (a, b, c))?
            }
            _ => later_action(tag, (a, b, c))?,
        };
        if write {
            world
                .load_pending(Command { tick, player, sequence, action })
                .map_err(|_| LoadError::Malformed)?;
        }
    }
    assert!(r.at <= r.bytes.len());
    Ok(())
}

/// Each player's copy of the first `saved` classes, as many as the save's build had room for; any
/// further one is as the rules have it.
fn read_stats(
    world: &mut World<'_>,
    r: &mut Reader<'_>,
    (write, version): (bool, u32),
    saved: usize,
) -> Result<(), LoadError> {
    let classes = world.rules.classes.len().max(1);
    assert_eq!(world.stats.len() % classes, 0, "a copy per player");
    for index in 0..world.stats.len() {
        let base = world.rules.classes[index % classes];
        if index % classes >= saved {
            if write {
                world.stats[index] = base;
            }
            continue;
        }
        let mut changed = base;
        changed.attack = r.f32()?;
        changed.reload_milliseconds = r.u32()?;
        changed.range = r.f32()?;
        changed.line_of_sight = r.f32()?;
        changed.hit_points = r.u32()?;
        // The speeds derived from the top speed follow it (`SetSpeed` 00628051).
        let speed = r.f32()?;
        if !speed.is_finite() {
            return Err(LoadError::Malformed);
        }
        crate::classes::set_speed(&mut changed, &base, speed);
        for armor in &mut changed.armor {
            *armor = r.f32()?;
        }
        for time in &mut changed.gather_milliseconds {
            *time = r.u32()?;
        }
        (changed.area_effect, changed.hero_morale, changed.carry_capacity) =
            (r.f32()?, r.f32()?, r.f32()?);
        changed.mana_maximum = r.u32()?;
        (changed.repair_rate, changed.reach.0) = (r.f32()?, r.f32()?);
        (changed.time_cut, changed.cost_cut) = (r.f32()?, r.f32()?);
        if !(0.0..=1.0).contains(&changed.time_cut) || !(0.0..=1.0).contains(&changed.cost_cut) {
            return Err(LoadError::Malformed);
        }
        read_upgrades(r, &mut changed, version)?;
        read_stat_powers(r, &mut changed)?;
        read_stat_media(r, &mut changed, &base, world.rules.catalog.graphics)?;
        if write {
            world.stats[index] = changed;
        }
    }
    assert!(r.at <= r.bytes.len());
    Ok(())
}

/// A class copy's upgrade state, as `stat` wrote it. Before version 275 the time left was in
/// whole milliseconds.
fn read_upgrades(r: &mut Reader<'_>, changed: &mut Class, version: u32) -> Result<(), LoadError> {
    let (low, high): ([u8; 8], [u8; 8]) = (r.take()?, r.take()?);
    changed.bought[..8].copy_from_slice(&low);
    changed.bought[8..].copy_from_slice(&high);
    changed.upgrade_queue = r.take()?;
    changed.upgrade_queued = u8::from_le_bytes(r.take()?);
    let left = r.u32()?;
    #[allow(clippy::cast_precision_loss, reason = "an hour is exact; more is refused")]
    let whole = left as f32;
    changed.upgrade_milliseconds = if version < 275 { whole } else { f32::from_bits(left) };
    let time = (0.0..=3_600_000.0).contains(&changed.upgrade_milliseconds);
    if !time || usize::from(changed.upgrade_queued) > crate::upgrades::QUEUE_MAX {
        return Err(LoadError::Malformed);
    }
    assert!(usize::from(changed.upgrade_queued) <= crate::upgrades::QUEUE_MAX, "a bounded queue");
    assert!(r.at <= r.bytes.len(), "read inside the save");
    Ok(())
}

/// A class copy's media, as `stat_media` wrote them; a changed graphic takes its animations
/// from `graphics`, and one the catalog lacks is malformed.
fn read_stat_media(
    r: &mut Reader<'_>,
    changed: &mut Class,
    base: &Class,
    graphics: &[crate::animation::Animations],
) -> Result<(), LoadError> {
    let [flag]: [u8; 1] = r.take()?;
    if flag > 1 {
        return Err(LoadError::Malformed);
    }
    if flag == 1 {
        (changed.graphic, changed.button) = (r.i32()?, r.i32()?);
        for sound in &mut changed.sounds {
            *sound = r.i32()?;
        }
    }
    if changed.graphic != base.graphic {
        let found = usize::try_from(changed.graphic).ok().and_then(|g| graphics.get(g));
        changed.animations = *found.ok_or(LoadError::Malformed)?;
    }
    assert!(flag == 1 || changed.graphic == base.graphic, "unchanged media are the class's");
    assert!(r.at <= r.bytes.len(), "read inside the save");
    Ok(())
}

/// A class copy's later stats, as `stat_powers` wrote them.
fn read_stat_powers(r: &mut Reader<'_>, changed: &mut Class) -> Result<(), LoadError> {
    changed.flight_milliseconds = r.u32()?;
    changed.mana_regeneration = r.u32()?;
    changed.healing_points = r.u32()?;
    changed.work_rate = r.f32()?;
    for area in &mut changed.area_effects {
        *area = i32::from_le_bytes(r.take()?);
    }
    let [priests, buildings]: [u8; 2] = r.take()?;
    if priests > 1 || buildings > 1 || changed.work_rate < 0.0 {
        return Err(LoadError::Malformed);
    }
    (changed.converts_priests, changed.converts_buildings) = (priests == 1, buildings == 1);
    let [still]: [u8; 1] = r.take()?;
    changed.marker_height = r.f32()?;
    changed.transport_capacity = r.u32()?;
    if still > 1 || changed.marker_height < 0.0 {
        return Err(LoadError::Malformed);
    }
    changed.herds_still = still == 1;
    assert!(changed.work_rate.is_finite(), "the reader takes finite floats");
    assert!(r.at <= r.bytes.len(), "read inside the save");
    Ok(())
}

/// A unit's animation state: which animation, its frame, the milliseconds carried, and the hold
/// flag (version 59).
/// A unit's animation, frame, carried milliseconds, and a byte of flags: bit 0 the hold, bit 1
/// high mode (`Unit::high`).
#[allow(clippy::type_complexity, reason = "the animation state as the unit keeps it")]
fn read_animation(r: &mut Reader<'_>) -> Result<(u8, u16, u32, bool, bool), LoadError> {
    let animation = u8::from_le_bytes(r.take()?);
    let frame = u16::from_le_bytes(r.take()?);
    let frame_milliseconds = r.u32()?;
    let flags = u8::from_le_bytes(r.take()?);
    let (held, high) = (flags & 1 != 0, flags & 2 != 0);
    let too_far = i32::from(frame) > crate::animation::FRAME_MAX;
    if usize::from(animation) >= crate::animation::GRAPHIC_INDEX.len() || too_far || flags > 3 {
        return Err(LoadError::Malformed);
    }
    assert!(usize::from(animation) < crate::animation::GRAPHIC_INDEX.len());
    assert!(r.at <= r.bytes.len());
    Ok((animation, frame, frame_milliseconds, held, high))
}

/// A unit's initial contact location and its last attacker, each present or not.
#[allow(clippy::type_complexity, reason = "two options read side by side")]
fn read_contact(r: &mut Reader<'_>) -> Result<(Option<(f32, f32)>, f32, Option<u32>), LoadError> {
    let (has_contact, cx, cy, yaw) = (r.bool()?, r.f32()?, r.f32()?, r.f32()?);
    let (has_attacker, attacker) = (r.bool()?, r.u32()?);
    if has_contact && !(cx.is_finite() && cy.is_finite() && yaw.is_finite()) {
        return Err(LoadError::Malformed);
    }
    let contact = has_contact.then_some((cx, cy));
    assert!(r.at <= r.bytes.len(), "read inside the save");
    assert!(contact.is_none_or(|(x, y)| x.is_finite() && y.is_finite()), "a place on the map");
    Ok((contact, yaw, has_attacker.then_some(attacker)))
}

/// Where a unit's area effects stood at the last beat: a flag, then two finite coordinates.
fn read_area_point(r: &mut Reader<'_>) -> Result<Option<(f32, f32)>, LoadError> {
    let listed = r.bool()?;
    let (x, y) = (f32::from_bits(r.u32()?), f32::from_bits(r.u32()?));
    if !x.is_finite() || !y.is_finite() || (!listed && (x, y) != (0.0, 0.0)) {
        return Err(LoadError::Malformed);
    }
    assert!(x.is_finite() && y.is_finite(), "a point");
    assert!(listed || x == 0.0, "nothing kept without one");
    Ok(listed.then_some((x, y)))
}

/// A unit's state read after its path's start: its body and rot timer, its mana, the start of
/// its conversion attempts, its morale and the morale calamities holding it.
/// The bit of a House count's byte that says the count is held (`Unit::houses_held`), and the
/// one of the first byte that says no beat has moved the effects yet (`Unit::houses_placed`).
const HOUSES_HELD: u8 = 0x80;
const HOUSES_UNPLACED: u8 = 0x40;
const _: () = assert!(crate::areas::MORALE_MAX < HOUSES_UNPLACED, "room above a count");

/// A unit's morale-from-buildings counts, with what [`read_houses`] takes from their top bits.
fn packed_houses(u: &Unit) -> [u8; 4] {
    let mut bytes = u.houses;
    for (slot, byte) in bytes.iter_mut().enumerate() {
        assert!(*byte <= crate::areas::MORALE_MAX, "a morale");
        *byte |= if u.houses_held >> slot & 1 != 0 { HOUSES_HELD } else { 0 };
    }
    bytes[0] |= if u.houses_placed { 0 } else { HOUSES_UNPLACED };
    assert!(u.houses_held < 1 << 4, "a bit a slot");
    bytes
}

/// A unit's morale-from-buildings counts (version 179), each a morale, whether a beat has moved
/// their effects and which are held (version 298; an older save has those bits clear).
fn read_houses(r: &mut Reader<'_>) -> Result<([u8; 4], bool, u8), LoadError> {
    let mut houses: [u8; 4] = r.take()?;
    let placed = houses[0] & HOUSES_UNPLACED == 0;
    houses[0] &= !HOUSES_UNPLACED;
    let mut held = 0u8;
    for (slot, byte) in houses.iter_mut().enumerate() {
        held |= u8::from(*byte & HOUSES_HELD != 0) << slot;
        *byte &= !HOUSES_HELD;
    }
    if houses.iter().any(|h| *h > crate::areas::MORALE_MAX) {
        return Err(LoadError::Malformed);
    }
    assert!(houses.iter().all(|h| *h <= crate::areas::MORALE_MAX), "morale counts");
    assert!(held < 1 << 4, "a bit a slot");
    Ok((houses, placed, held))
}

/// Where a unit stood as a trigger took it off the map (`crate::stood`): two floats, finite or
/// the unset mark.
fn read_stood(r: &mut Reader<'_>) -> Result<crate::stood::Stood, LoadError> {
    let stood = crate::stood::Stood(r.f32()?, r.f32()?);
    if !stood.0.is_finite() || !stood.1.is_finite() {
        return Err(LoadError::Malformed);
    }
    assert!(stood.0.is_finite(), "a point");
    assert!(r.at <= r.bytes.len(), "read inside the save");
    Ok(stood)
}

fn read_powers(r: &mut Reader<'_>, alive: bool) -> Result<Unit, LoadError> {
    let (corpse, rot, scale) = (r.u32()?, i32::from_le_bytes(r.take()?), r.f32()?);
    let collision_radius = r.f32()?;
    // Any count of milliseconds: a landed wreck's is its decay animation's (`crate::crash`).
    if !scale.is_finite() || !collision_radius.is_finite() {
        return Err(LoadError::Malformed);
    }
    let (mana, conversion_start) = (r.u32()?, r.u32()?);
    let (morale, shielded) = (u8::from_le_bytes(r.take()?), u8::from_le_bytes(r.take()?));
    let (heartened, shaken) = (u8::from_le_bytes(r.take()?), u8::from_le_bytes(r.take()?));
    let (cloaked, hidden, cloak_range) = (r.bool()?, r.bool()?, u8::from_le_bytes(r.take()?));
    let opacity = f32::from_bits(r.u32()?);
    let (wonder_since, wonder_listed) = (r.u32()?, r.bool()?);
    let pace = u16::from_le_bytes(r.take()?);
    let lane = u8::from_le_bytes(r.take()?);
    if lane > LANE_MAX {
        return Err(LoadError::Malformed);
    }
    let formation_slot = match u8::from_le_bytes(r.take()?) {
        NO_SLOT => None,
        byte => Some(group_word_after(r, byte)?),
    };
    if formation_slot.is_some_and(|s| usize::from(s) >= crate::group_move::MEMBERS_MAX) {
        return Err(LoadError::Malformed);
    }
    let group = u16::from_le_bytes(r.take()?);
    let group_rank = group_word(r)?;
    let ranks = usize::from(group_rank) < crate::group_move::MEMBERS_MAX;
    if usize::from(group) > crate::active_groups::GROUPS_MAX || !ranks {
        return Err(LoadError::Malformed);
    }
    let (claiming, bits) = (r.bool()?, [r.u32()?, r.u32()?, r.u32()?]);
    let [along, across, height] = bits.map(f32::from_bits);
    let finite = along.is_finite() && across.is_finite() && height.is_finite();
    if (claiming && (!finite || group == crate::active_groups::NO_GROUP))
        || (!claiming && bits != [0; 3])
    {
        return Err(LoadError::Malformed);
    }
    let claim = claiming.then_some((along, across, height));
    let capping = r.bool()?;
    let words = (r.u32()?, r.u32()?, r.u32()?);
    if !capping && words != (0, 0, 0) {
        return Err(LoadError::Malformed);
    }
    let capped = capping.then_some(words);
    let kills = u16::from_le_bytes(r.take()?);
    let crowding = r.u32()?;
    let (houses, houses_placed, houses_held) = read_houses(r)?;
    let area_point = read_area_point(r)?;
    let stance = Some(u8::from_le_bytes(r.take()?)).filter(|s| *s != u8::MAX);
    let rally = read_rallies(r)?;
    let (marks, selected, deleted) = ([r.u32()?, r.u32()?, r.u32()?], r.u32()?, r.bool()?);
    if morale > crate::areas::MORALE_MAX
        || shielded & !crate::areas::RECEIVED != 0
        || !(0.0..=crate::cloak::SEEN_OPACITY).contains(&opacity)
        || (cloak_range > 0 && shielded & crate::areas::CLOAK_RECEIVED == 0)
        || usize::from(heartened) > crate::calamity::CALAMITIES_MAX
        || usize::from(shaken) > crate::calamity::CALAMITIES_MAX
        || selected >> PLAYER_COUNT_MAX != 0
    {
        return Err(LoadError::Malformed);
    }
    assert!(usize::from(shaken) <= crate::calamity::CALAMITIES_MAX, "one count a calamity");
    assert!(morale <= crate::areas::MORALE_MAX, "a morale within its range");
    assert!(r.at <= r.bytes.len(), "read inside the save");
    let unit = Unit {
        corpse,
        rot,
        scale,
        collision_radius,
        mana,
        conversion_start,
        morale,
        shielded,
        cloaked,
        hidden,
        cloak_range,
        opacity,
        heartened,
        shaken,
        wonder_since,
        wonder_listed,
        pace,
        lane,
        formation_slot,
        group,
        group_rank,
        claim,
        capped,
        kills,
        crowding,
        houses,
        houses_placed,
        houses_held,
        area_point,
        stance,
        rally,
        marks,
        selected,
        deleted,
        ..Unit::default()
    };
    only_gone_deleted(alive, &unit)?;
    Ok(unit)
}

/// A building's rally goals: their count, then each goal's tag and three words
/// (`crate::rally::Rally::words`), with [`COUNTED`] on the tag and a word more for a garrison
/// goal's own count.
fn put_rallies(w: &mut Writer<'_>, u: &Unit) {
    let before = w.at;
    let goals = u.rally.goals();
    w.put(&[u8::try_from(goals.len()).expect("at most RALLIES_MAX")]);
    let mut counted = 0;
    for goal in goals {
        let (tag, a, b, c) = goal.words();
        assert!(tag & COUNTED == 0, "a tag below the mark");
        w.put(&[tag | if goal.counted().is_some() { COUNTED } else { 0 }]);
        w.put(&a.to_le_bytes());
        w.put(&b.to_le_bytes());
        w.put(&c.to_le_bytes());
        if let Some(count) = goal.counted() {
            w.put(&count.to_le_bytes());
            counted += 1;
        }
    }
    assert_eq!(w.at - before, 1 + 13 * goals.len() + 4 * counted, "a count and the goals");
}

/// The rally goals [`put_rallies`] wrote.
fn read_rallies(r: &mut Reader<'_>) -> Result<crate::units::Rallies, LoadError> {
    let before = r.at;
    let count = usize::from(u8::from_le_bytes(r.take()?));
    if count > crate::units::RALLIES_MAX {
        return Err(LoadError::Malformed);
    }
    let mut goals = [crate::rally::Rally::default(); crate::units::RALLIES_MAX];
    let mut counted = 0;
    for goal in &mut goals[..count] {
        let tag = u8::from_le_bytes(r.take()?);
        let words = (tag & !COUNTED, r.u32()?, r.u32()?, r.u32()?);
        let kept = if tag & COUNTED != 0 { Some(r.u32()?) } else { None };
        if kept.is_some() && r.version() < COUNTS_VERSION {
            return Err(LoadError::Malformed);
        }
        counted += usize::from(kept.is_some());
        let rally = crate::rally::Rally::from_words(words).ok_or(LoadError::Malformed)?;
        *goal = rally.with_count(kept).ok_or(LoadError::Malformed)?;
    }
    let rallies = crate::units::Rallies::from_goals(&goals[..count]).ok_or(LoadError::Malformed)?;
    assert_eq!(rallies.goals().len(), count, "every goal read");
    assert_eq!(r.at - before, 1 + 13 * count + 4 * counted, "the width put_rallies writes");
    Ok(rallies)
}

/// Only a unit with nothing left of it, no life and no body, is deleted.
fn only_gone_deleted(alive: bool, powers: &Unit) -> Result<(), LoadError> {
    if powers.deleted && (alive || powers.corpse > 0) {
        return Err(LoadError::Malformed);
    }
    assert!(!powers.deleted || (!alive && powers.corpse == 0), "gone");
    Ok(())
}

/// A unit, and its production queue's items and length apart: the world gives it a queue. The
/// goals behind its head go into `room`, and how many comes last.
fn read_unit(
    r: &mut Reader<'_>,
    classes: usize,
    room: &mut GoalRoom,
) -> Result<(Unit, ReadQueue, usize), LoadError> {
    let (id, class, owner, lives) = (
        r.u32()?,
        u16::from_le_bytes(r.take()?),
        u8::from_le_bytes(r.take()?),
        u8::from_le_bytes(r.take()?),
    );
    if lives > if r.version() < 347 { 1 } else { COPY_AT_NONE } {
        return Err(LoadError::Malformed);
    }
    let (alive, copied) = (lives != 0, lives == COPY_AT_NONE);
    let (x, y, hit_points) = (r.f32()?, r.f32()?, r.u32()?);
    if usize::from(class) >= classes || usize::from(owner) >= PLAYER_COUNT_MAX {
        return Err(LoadError::Malformed);
    }
    let order = read_order(r)?;
    let (reload_milliseconds, load, amount, load_type) =
        (r.i32()?, r.u32()?, r.u32()?, u8::from_le_bytes(r.take()?));
    let (timer_milliseconds, scan_milliseconds, production_milliseconds) =
        (r.i32()?, r.i32()?, r.i32()?);
    let (returning, foundation, frozen, held, arrived) =
        (r.bool()?, r.bool()?, r.bool()?, r.bool()?, r.bool()?);
    let (begun, unpaid) = (r.bool()?, r.bool()?);
    let kept = u8::from_le_bytes(r.take()?);
    let (undeletable, afflictions) = (kept & 1 != 0, kept >> 1);
    if afflictions & !AFFLICTIONS != 0 || (afflictions != 0 && r.version() < MARKS_VERSION) {
        return Err(LoadError::Malformed);
    }
    let queue = read_queue(r)?;
    let action = u16::from_le_bytes(r.take()?);
    let mut goal = read_goal(r)?;
    let waiting = read_queued(r, &goal, room)?;
    read_queued_spots(r, room, waiting)?;
    let (contact, contact_yaw, attacker) = read_contact(r)?;
    let goal_stamp = r.u32()?;
    let (yaw, speed, yaw_rate, z) = (r.f32()?, r.f32()?, r.f32()?, r.f32()?);
    let (animation, frame, frame_milliseconds, animation_held, high) = read_animation(r)?;
    let stood = read_stood(r)?;
    // The yaw is here for the file's axes, which are kept with it (`crate::file_axes`).
    let powers = Unit { high, stood, yaw, ..read_powers(r, alive)? };
    let path = read_path(r, powers)?;
    let (blocked_ms, blocked_before_ms) = (r.f32()?, r.f32()?);
    let physics = crate::behavior::Physics::from_code(u8::from_le_bytes(r.take()?))
        .ok_or(LoadError::Malformed)?;
    let short_path = read_short_path(r)?;
    let approach = read_approach(r)?;
    let lead_height = read_lead_height(r)?;
    let (carriage, kept) = read_carriage(r, held, path)?;
    let carriage = read_place(r, carriage)?;
    let carriage = read_given_up(r, carriage)?;
    let carriage = read_repath_state(r, carriage)?;
    let mut carriage = read_chain(r, carriage)?;
    if let Some(kept) = kept {
        let queued = room.goals[..waiting].iter_mut();
        queued.chain([&mut goal, &mut carriage.chain.order]).for_each(|g| take_ends(g, kept));
    }
    let unit = Unit {
        id,
        class,
        owner,
        alive,
        copied,
        x,
        y,
        hit_points,
        order,
        reload_milliseconds,
        load,
        load_type,
        amount,
        timer_milliseconds,
        returning,
        scan_milliseconds,
        foundation,
        begun,
        unpaid,
        undeletable,
        afflictions,
        production_milliseconds,
        frozen,
        held,
        action,
        goal,
        goal_stamp,
        contact,
        // The point an ended contact left comes after the units (`read_contact_points`).
        contact_point: contact.unwrap_or((0.0, 0.0)),
        contact_yaw,
        attacker,
        arrived,
        blocked_ms,
        blocked_before_ms,
        physics,
        short_path,
        approach,
        lead_height,
        yaw,
        speed,
        yaw_rate,
        z,
        animation,
        frame,
        frame_milliseconds,
        animation_held,
        ..carriage
    };
    // Below 0 hit points only while it stands with none, as a copy so marked does.
    if (unit.sunk > 0 || unit.copied) && !unit.spent() {
        return Err(LoadError::Malformed);
    }
    assert!(usize::from(unit.class) < classes);
    assert_eq!((unit.queue_at, unit.queue_length), (0, 0), "no queue until the world gives one");
    assert!(unit.queued.is_empty(), "no goals until the world gives them");
    Ok((unit, queue, waiting))
}

/// A unit's animation state: which animation, its frame, the milliseconds carried and the hold
/// flag (version 59).
fn animation_state(w: &mut Writer<'_>, u: &Unit) {
    assert!(usize::from(u.animation) < crate::animation::GRAPHIC_INDEX.len());
    assert!(i32::from(u.frame) <= crate::animation::FRAME_MAX, "a frame of the clamped data");
    w.put(&[u.animation]);
    w.put(&u.frame.to_le_bytes());
    w.put(&u.frame_milliseconds.to_le_bytes());
    w.put(&[u8::from(u.animation_held) | u8::from(u.high) << 1]);
}

/// A gather goal's short path (`Unit::short_path`): a flag, then the two ids (0 for none).
fn short_path(w: &mut Writer<'_>, short: Option<(u32, u32)>) {
    let (resource, storage) = short.unwrap_or((0, 0));
    let before = w.at;
    w.put(&[u8::from(short.is_some())]);
    w.put(&resource.to_le_bytes());
    w.put(&storage.to_le_bytes());
    assert!(short.is_some() || (resource, storage) == (0, 0), "none writes zeros");
    assert_eq!(w.at - before, 9, "a flag and two words, as read_short_path reads");
}

/// A goal's standing point (`Unit::approach`, version 89): a flag, then x and y (0 for none).
fn approach(w: &mut Writer<'_>, point: Option<(f32, f32)>) {
    let (x, y) = point.unwrap_or((0.0, 0.0));
    let before = w.at;
    w.put(&[u8::from(point.is_some())]);
    w.put(&x.to_bits().to_le_bytes());
    w.put(&y.to_bits().to_le_bytes());
    assert!(point.is_some() || (x, y) == (0.0, 0.0), "none writes zeros");
    assert_eq!(w.at - before, 9, "a flag and two floats, as read_approach reads");
}

/// The height of an attack goal's stored point (`Unit::lead_height`, version 173): a flag,
/// then the height (0 for none).
fn lead_height(w: &mut Writer<'_>, height: Option<f32>) {
    let z = height.unwrap_or(0.0);
    w.put(&[u8::from(height.is_some())]);
    w.put(&z.to_bits().to_le_bytes());
    assert!(height.is_some() || z == 0.0, "none writes zero");
    assert!(z.is_finite(), "a height");
}

/// A height as [`lead_height`] wrote it.
fn read_lead_height(r: &mut Reader<'_>) -> Result<Option<f32>, LoadError> {
    let (some, z) = (r.bool()?, r.f32()?);
    if !z.is_finite() || (!some && z != 0.0) {
        return Err(LoadError::Malformed);
    }
    assert!(z.is_finite());
    Ok(some.then_some(z))
}

/// A standing point as [`approach`] wrote it.
fn read_approach(r: &mut Reader<'_>) -> Result<Option<(f32, f32)>, LoadError> {
    let before = r.at;
    let (some, x, y) = (r.bool()?, r.f32()?, r.f32()?);
    if !(x.is_finite() && y.is_finite()) || (!some && (x, y) != (0.0, 0.0)) {
        return Err(LoadError::Malformed);
    }
    assert!(x.is_finite() && y.is_finite());
    assert_eq!(r.at - before, 9, "the width approach writes");
    Ok(some.then_some((x, y)))
}

/// A short path as [`short_path`] wrote it.
/// One target given up on: both tiles, the target's id and the expiry.
fn mark(w: &mut Writer<'_>, entry: &crate::behavior::unreachable::Entry) {
    let before = w.at;
    for half in [entry.own.0, entry.own.1, entry.tile.0, entry.tile.1] {
        w.put(&half.to_le_bytes());
    }
    w.put(&entry.id.to_le_bytes());
    w.put(&entry.until.to_le_bytes());
    assert_eq!(w.at - before, 16, "16 bytes a mark");
}

/// What [`mark`] wrote.
fn read_mark(r: &mut Reader<'_>) -> Result<crate::behavior::unreachable::Entry, LoadError> {
    let mut halves = [0u16; 4];
    for half in &mut halves {
        *half = u16::from_le_bytes(r.take()?);
    }
    let (id, until) = (r.u32()?, r.u32()?);
    if until < crate::behavior::unreachable::MARK_MS {
        return Err(LoadError::Malformed);
    }
    assert!(r.at >= 16, "16 bytes read");
    let (own, tile) = ((halves[0], halves[1]), (halves[2], halves[3]));
    Ok(crate::behavior::unreachable::Entry { own, tile, id, until })
}

/// The targets a unit has given up on (`crate::behavior::unreachable`): the count, then each
/// entry's tiles, id and expiry. The older ones past a unit's own follow in [`older_marks`].
fn given_up(w: &mut Writer<'_>, u: &Unit) {
    let entries = u.unreachable.entries();
    let before = w.at;
    w.put(&[u8::try_from(entries.len()).expect("a few")]);
    entries.iter().for_each(|entry| mark(w, entry));
    assert!(entries.len() <= crate::behavior::unreachable::ENTRIES_MAX, "a set that fits");
    assert_eq!(w.at - before, 1 + 16 * entries.len(), "the count, then 16 bytes an entry");
}

/// What RepathAroundObstacle left on the unit (`crate::behavior::repath`): its blocker's id
/// (`u32::MAX` for none), its sidesteps' target and count, and its avoided tiles' words.
fn repath_state(w: &mut Writer<'_>, u: &Unit) {
    let before = w.at;
    w.put(&u.blocker.unwrap_or(u32::MAX).to_le_bytes());
    w.put(&u.sidesteps.0.to_le_bytes());
    w.put(&[u.sidesteps.1]);
    let words = u.avoid.words();
    for word in words {
        w.put(&word.to_le_bytes());
    }
    assert_eq!(words.len(), crate::behavior::repath::AVOID_WORDS, "every word");
    assert!(u.blocker != Some(u32::MAX), "an id, not the mark of none");
    assert_eq!(w.at - before, 9 + 4 * words.len(), "two words, a byte and the avoided words");
}

fn read_repath_state(r: &mut Reader<'_>, unit: Unit) -> Result<Unit, LoadError> {
    use crate::behavior::repath::{AVOID_WORDS, Avoid};
    let before = r.at;
    let blocker = r.u32()?;
    let sidesteps = (r.u32()?, u8::from_le_bytes(r.take()?));
    let mut words = [0u32; AVOID_WORDS];
    for word in &mut words {
        *word = r.u32()?;
    }
    let avoid = Avoid::from_words(words).ok_or(LoadError::Malformed)?;
    let blocker = (blocker != u32::MAX).then_some(blocker);
    assert!(blocker != Some(u32::MAX), "none read as none");
    assert_eq!(r.at - before, 9 + 4 * AVOID_WORDS, "the width repath_state writes");
    Ok(Unit { blocker, blocker_tile: None, sidesteps, avoid, ..unit })
}

/// The bit of an auto-path's count that says waypoints past the chain's own follow it.
const FAR: u8 = 0x80;
const _: () = assert!(crate::routes::CHAIN_MAX < FAR as usize, "a count leaves the bit clear");

/// The unit's auto-path (`crate::routes`): whether a goal is routed, its key, and the auto
/// waypoints.
fn chain(w: &mut Writer<'_>, (world, u): (&World<'_>, &Unit)) {
    let (tag, first, second) = u.chain.routed.unwrap_or((u8::MAX, 0, 0));
    let before = w.at;
    let far = u.chain.far.len();
    w.put(&[tag, u.chain.count | if far > 0 { FAR } else { 0 }]);
    w.put(&first.to_le_bytes());
    w.put(&second.to_le_bytes());
    for (at, (x, y)) in u.chain.tiles().iter().enumerate() {
        w.put(&x.to_le_bytes());
        w.put(&y.to_le_bytes());
        // Each waypoint's point (version 159): a tile's centre, or a group's exact point. Bit 1
        // is whether it engages (version 292).
        let engages = u8::from(u.chain.engages(at)) << 1;
        match u.chain.point(at) {
            crate::behavior::Point::Centre => w.put(&[engages]),
            crate::behavior::Point::Exact { x, y, z } => {
                w.put(&[1 | engages]);
                [x, y, z].iter().for_each(|word| w.put(&word.to_le_bytes()));
            }
        }
    }
    goal(w, &u.chain.order);
    w.put(&[u8::from(u.chain.behind)]);
    if far > 0 {
        // Those past its own, nearest first (version 318).
        w.put(&u16::try_from(far).expect("a bounded walk").to_le_bytes());
        for target in world.far_targets(u) {
            goal(w, &Goal { target, ..Goal::default() });
        }
    }
    assert!(u.chain.routed.is_some() || u.chain.count == 0, "no waypoints without a route");
    let waypoints = usize::from(u.chain.count);
    assert!(w.at - before > 10 + 5 * waypoints, "the key, each waypoint, behind");
}

fn read_chain(r: &mut Reader<'_>, unit: Unit) -> Result<Unit, LoadError> {
    let before = r.at;
    let (tag, count) = (u8::from_le_bytes(r.take()?), u8::from_le_bytes(r.take()?));
    let (count, far) = (count & !FAR, count & FAR != 0);
    let (first, second) = (r.u32()?, r.u32()?);
    if usize::from(count) > crate::routes::CHAIN_MAX || (tag == u8::MAX && count > 0) {
        return Err(LoadError::Malformed);
    }
    let routed = (tag != u8::MAX).then_some((tag, first, second));
    let mut chain = crate::routes::Chain::read(count, routed);
    for at in 0..usize::from(count) {
        let tile = (u16::from_le_bytes(r.take()?), u16::from_le_bytes(r.take()?));
        let kind = u8::from_le_bytes(r.take()?);
        let point = match kind & !2 {
            0 => crate::behavior::Point::Centre,
            1 => {
                let (x, y, z) = (r.u32()?, r.u32()?, r.u32()?);
                let finite = [x, y, z].iter().all(|w| f32::from_bits(*w).is_finite());
                if !finite {
                    return Err(LoadError::Malformed);
                }
                crate::behavior::Point::Exact { x, y, z }
            }
            _ => return Err(LoadError::Malformed),
        };
        chain.put(at, tile, point, kind & 2 != 0);
    }
    chain.order = read_goal(r)?;
    chain.behind = match u8::from_le_bytes(r.take()?) {
        0 => false,
        1 => true,
        _ => return Err(LoadError::Malformed),
    };
    if count > 0 && !chain.order.is_some() && !chain.behind {
        return Err(LoadError::Malformed);
    }
    if far {
        r.far = Some(far_waypoints(r, count)?);
    }
    assert!(chain.tiles().len() == usize::from(count));
    assert!(r.at - before > 10 + 5 * usize::from(count), "the key, each waypoint, behind");
    read_queue_one(r, Unit { chain, ..unit })
}

/// The waypoints past a chain's own `count`, checked: where they start and how many.
fn far_waypoints(r: &mut Reader<'_>, count: u8) -> Result<(usize, usize), LoadError> {
    use crate::far_waypoints::{BLOCK, UNIT_BLOCKS_MAX};
    let far = usize::from(u16::from_le_bytes(r.take()?));
    let whole = far > 0 && far % BLOCK == 0 && far <= UNIT_BLOCKS_MAX * BLOCK;
    if count == 0 || !whole {
        return Err(LoadError::Malformed);
    }
    let start = r.at;
    for _ in 0..far {
        let Target::Location { .. } = read_goal(r)?.target else {
            return Err(LoadError::Malformed);
        };
    }
    assert!(r.at > start, "some read");
    assert!(r.at <= r.bytes.len(), "read inside the save");
    Ok((start, far))
}

/// Gives unit `index`, just put in the world, the `far` waypoints that start at byte `at`.
fn read_far(
    world: &mut World<'_>,
    index: u32,
    bytes: &[u8],
    (at, far): (usize, usize),
) -> Result<(), LoadError> {
    #[allow(clippy::large_stack_arrays, reason = "one unit's at a time, on load")]
    let mut targets =
        [Target::None; crate::far_waypoints::UNIT_BLOCKS_MAX * crate::far_waypoints::BLOCK];
    let mut r = Reader { bytes, at, checks: None, queued: None, far: None };
    for target in &mut targets[..far] {
        *target = read_goal(&mut r)?.target;
    }
    assert!(far <= targets.len(), "checked as they were read");
    assert!(world.units[crate::map::index(index)].chain.count > 0, "behind nearer ones");
    world.far_restore(index, &targets[..far]);
    Ok(())
}

/// An airplane's goal queue 1 and its timer (`crate::queue_one`), then the turret angles.
fn read_queue_one(r: &mut Reader<'_>, unit: Unit) -> Result<Unit, LoadError> {
    let queue_one = read_goal(r)?;
    let (running, start, duration) = (r.bool()?, r.u32()?, r.u32()?);
    if !running && (start, duration) != (0, 0) {
        return Err(LoadError::Malformed);
    }
    let queue_one_timer = running.then_some((start, duration));
    assert!(running == queue_one_timer.is_some(), "read as written");
    // The turret angles follow the chain (version 80).
    read_turret_angles(r, Unit { queue_one, queue_one_timer, ..unit })
}

/// The turret angles (version 80): every slot, each a finite angle within a turn; then the
/// flier's attitude and the waypoints' heights (version 97), each finite, and the weapon mount
/// (version 104).
fn read_turret_angles(r: &mut Reader<'_>, unit: Unit) -> Result<Unit, LoadError> {
    let mut angles = [0.0f32; crate::turrets::TURRETS_MAX];
    for angle in &mut angles {
        *angle = r.f32()?;
        if !angle.is_finite() || angle.abs() > 4.0 {
            return Err(LoadError::Malformed);
        }
    }
    assert!(angles.iter().all(|a| a.abs() <= 4.0), "angles within a turn");
    let words = [r.u32()?, r.u32()?, r.u32()?, r.u32()?];
    let attitude = crate::flight::Attitude::from_words(words).ok_or(LoadError::Malformed)?;
    assert!(attitude.altitude.is_finite(), "checked above");
    let mut heights = [0.0f32; WAYPOINTS_MAX];
    for height in &mut heights {
        *height = r.f32()?;
        if !height.is_finite() || height.abs() > 1.0e6 {
            return Err(LoadError::Malformed);
        }
    }
    assert!(heights.iter().all(|h| h.is_finite()), "checked above");
    // The weapon mount (version 104), one of an animation's mounts at most.
    let weapon_mount = u8::from_le_bytes(r.take()?);
    if usize::from(weapon_mount) >= crate::models::MOUNTS_PER_ANIMATION_MAX {
        return Err(LoadError::Malformed);
    }
    // A building's next ship exit angle (version 198), finite.
    let exit_angle = r.f32()?;
    if !exit_angle.is_finite() {
        return Err(LoadError::Malformed);
    }
    // A flier's tile off the map (version 204): a flag, then a tile of the largest map. The
    // flag is 2 for a building whose tile is its middle's.
    let [off] = r.take::<1>()?;
    let (off_x, off_y) = (u16::from_le_bytes(r.take()?), u16::from_le_bytes(r.take()?));
    let largest = crate::map::SIDE_MAX;
    if off > 4 || u32::from(off_x) >= largest || u32::from(off_y) >= largest {
        return Err(LoadError::Malformed);
    }
    let (off_map, tile_on_middle) = ((off == 1).then_some((off_x, off_y)), off == 2);
    let kept = crate::units::KeptTile { tile: (off_x, off_y), single: off == 4 };
    let unit = Unit { kept_tile: (off > 2).then_some(kept), ..unit };
    // A sea animal's kept yaw (version 217): a flag, then a finite yaw; the flag's bit 1 is the
    // computer player's hold (version 223), its bit 2 the held tilt whose angles follow (263).
    let ([kept], kept_yaw) = (r.take::<1>()?, r.f32()?);
    let (pitch, roll) = (r.f32()?, r.f32()?);
    let turned = |angle: f32| angle.abs() <= 2.0 * crate::scalar::HALF_PI + 1.0e-5;
    if kept > 127 || !kept_yaw.is_finite() || !turned(pitch) || !turned(roll) {
        return Err(LoadError::Malformed);
    }
    let held_tilt = (kept & 4 == 4).then_some((pitch, roll));
    // Its bit 3 is a graphic of the catalog (version 339), not the empty one.
    let made_graphic = if kept & 8 == 8 { r.i32()? } else { 0 };
    if (kept & 8 == 8) != (made_graphic > 0) {
        return Err(LoadError::Malformed);
    }
    // Its bit 4 is a standing building below 0 hit points (version 347).
    let sunk = if kept & 16 == 16 { r.u32()? } else { 0 };
    if (kept & 16 == 16) != (sunk > 0) || i32::try_from(sunk).is_err() {
        return Err(LoadError::Malformed);
    }
    // Its bit 5 is a resource type given to one that carries nothing (version 347).
    let given_type = if kept & 32 == 32 { r.take::<1>()?[0] } else { 0 };
    if (kept & 32 == 32) != (given_type > 0) || given_type > 6 {
        return Err(LoadError::Malformed);
    }
    // Its bit 6 is the axes of its file (version 347).
    let mut axes = [0.0f32; crate::file_axes::AXES];
    if kept & 64 == 64 {
        for axis in &mut axes {
            *axis = r.f32()?;
        }
    }
    let file_axes = crate::file_axes::FileAxes::of(axes, unit.yaw).filter(|_| kept & 64 == 64);
    if (kept & 64 == 64) != file_axes.is_some() {
        return Err(LoadError::Malformed);
    }
    let unit = Unit { file_axes, ..unit };
    let unit = Unit { sunk, given_type, ..unit };
    let (kept_yaw, computer_hold) = ((kept & 1 == 1).then_some(kept_yaw), kept & 2 == 2);
    let unit = Unit { turret_angles: angles, attitude, waypoint_heights: heights, ..unit };
    let unit = Unit { off_map, tile_on_middle, ..unit };
    let unit = Unit { made_graphic, ..unit };
    Ok(Unit { weapon_mount, exit_angle, kept_yaw, held_tilt, computer_hold, ..unit })
}

fn read_given_up(r: &mut Reader<'_>, unit: Unit) -> Result<Unit, LoadError> {
    use crate::behavior::unreachable::{ENTRIES_MAX, Entry, Set};
    let before = r.at;
    let count = usize::from(u8::from_le_bytes(r.take()?));
    if count > ENTRIES_MAX {
        return Err(LoadError::Malformed);
    }
    let mut entries = [Entry::default(); ENTRIES_MAX];
    for entry in &mut entries[..count] {
        *entry = read_mark(r)?;
    }
    let unreachable = Set::from_entries(&entries[..count]).ok_or(LoadError::Malformed)?;
    assert!(usize::from(unreachable.count) == count, "every entry read");
    assert_eq!(r.at - before, 1 + 16 * count, "the width given_up writes");
    Ok(Unit { unreachable, ..unit })
}

fn read_short_path(r: &mut Reader<'_>) -> Result<Option<(u32, u32)>, LoadError> {
    let before = r.at;
    let (short, resource, storage) = (r.bool()?, r.u32()?, r.u32()?);
    if !short && (resource, storage) != (0, 0) {
        return Err(LoadError::Malformed);
    }
    assert!(r.at >= 9, "nine bytes read");
    assert_eq!(r.at - before, 9, "the width short_path writes");
    Ok(short.then_some((resource, storage)))
}

/// A unit's place on the active list, and a citizen's worker place and waiting spot (`u32::MAX`
/// for none), as `carriage` wrote them.
fn read_place(r: &mut Reader<'_>, unit: Unit) -> Result<Unit, LoadError> {
    let unit = Unit { activation: r.u32()?, leaving: r.bool()?, startled: r.bool()?, ..unit };
    let (place, has_spot) = (r.u32()?, r.bool()?);
    let (x, y, z) = (r.f32()?, r.f32()?, r.f32()?);
    let spot = has_spot.then_some((x, y, z));
    if spot.is_some_and(|(x, y, _)| !(0.0..1024.0).contains(&x) || !(0.0..1024.0).contains(&y)) {
        return Err(LoadError::Malformed);
    }
    let seen_hit_points = r.u32()?;
    let place = (place != u32::MAX).then_some(place);
    let mut unit = Unit { place, spot, seen_hit_points, ..unit };
    unit.build_count = u8::from_le_bytes(r.take()?);
    if usize::from(unit.build_count) > crate::behavior::BUILD_QUEUE_MAX {
        return Err(LoadError::Malformed);
    }
    for site in &mut unit.builds[..usize::from(unit.build_count)] {
        *site = r.u32()?;
    }
    let last = r.u32()?;
    unit.last_gathered = (last != u32::MAX).then_some(last);
    assert!(unit.place.is_none_or(|p| p != u32::MAX), "none is not an id");
    assert!(r.at >= 9, "two words and a count read");
    Ok(unit)
}

fn read_order(r: &mut Reader<'_>) -> Result<Order, LoadError> {
    let (tag, value) = (u8::from_le_bytes(r.take()?), r.u32()?);
    let half = |v: u32| u16::try_from(v).map_err(|_| LoadError::Malformed);
    let order = match tag {
        0 => Order::Idle,
        1 => Order::Move { goal: (half(value >> 16)?, half(value & 0xffff)?) },
        2 => Order::Attack { target: value },
        5 => Order::AttackGround { point: (half(value >> 16)?, half(value & 0xffff)?) },
        _ => return Err(LoadError::Malformed),
    };
    assert!(tag <= 5);
    assert!(r.at <= r.bytes.len());
    Ok(order)
}

/// A production queue's items, as many as its length says.
type ReadQueue = ([Item; QUEUE_MAX], u16);
/// Room for the goals behind a unit's head as a save holds them, and their points: one for a
/// whole load, since a queue may be long.
struct GoalRoom {
    goals: [Goal; crate::goal_queues::QUEUED_MAX],
    spots: [crate::goal_queues::Spot; crate::goal_queues::QUEUED_MAX],
}

/// A production queue: its length, which must fit the port's bound (the edge: a longer one is
/// refused here, so the world never sees it), then each item, none empty.
fn read_queue(r: &mut Reader<'_>) -> Result<ReadQueue, LoadError> {
    let short = u8::from_le_bytes(r.take()?);
    let long = short == LONG_QUEUE && r.version() >= LONG_QUEUE_VERSION;
    let length = if long { u16::from_le_bytes(r.take()?) } else { u16::from(short) };
    if usize::from(length) > QUEUE_MAX {
        return Err(LoadError::Malformed);
    }
    let mut queue = [Item::Empty; QUEUE_MAX];
    for item in &mut queue[..usize::from(length)] {
        let (tag, value) = (u8::from_le_bytes(r.take()?), u16::from_le_bytes(r.take()?));
        *item = match tag {
            1 => Item::Unit(value),
            2 => Item::Research(value),
            _ => return Err(LoadError::Malformed),
        };
    }
    assert!(usize::from(length) <= QUEUE_MAX);
    assert!(queue[usize::from(length)..].iter().all(|i| *i == Item::Empty), "only items read");
    Ok((queue, length))
}

/// A path: its waypoints, how many there are and the next one. A path dropped by an order
/// keeps its index with no waypoints, so only the room bounds the index.
/// A unit's garrison count and the garrison it is bound for (`u32::MAX` for none).
fn read_garrison(r: &mut Reader<'_>) -> Result<(u32, Option<u32>), LoadError> {
    let (count, into) = (r.u32()?, r.u32()?);
    if count > 1000 {
        return Err(LoadError::Malformed);
    }
    assert!(count <= 1000, "a garrison's room is at most a thousand");
    assert!(r.at <= r.bytes.len(), "read inside the save");
    Ok((count, Some(into).filter(|g| *g != u32::MAX)))
}

/// How far a gate stands open: shut, the fifths of a save before version 290, or the float.
fn read_gate_open(r: &mut Reader<'_>) -> Result<f32, LoadError> {
    let open = match u8::from_le_bytes(r.take()?) {
        GATE_FLOAT => r.f32()?,
        fifths if fifths < GATE_FLOAT => f32::from(fifths) / 5.0,
        _ => return Err(LoadError::Malformed),
    };
    if !(0.0..=1.0).contains(&open) {
        return Err(LoadError::Malformed);
    }
    assert!(open.is_finite(), "a number");
    assert!(open <= 1.0, "between closed and open");
    Ok(open)
}

/// `unit` with its garrison count, the garrison it is bound for, its state with a transport,
/// and how far it stands open as a gate, as saved.
fn read_carriage(
    r: &mut Reader<'_>,
    held: bool,
    unit: Unit,
) -> Result<(Unit, Option<UnloadEnds>), LoadError> {
    let (garrison, garrison_into) = read_garrison(r)?;
    let ferry = read_ferry(r, held)?;
    let gate_open = read_gate_open(r)?;
    let boarded = r.u32()?;
    let kept = read_unload_points(r)?;
    let (container, next) = (r.u32()?, r.u32()?);
    let heal_search = f32::from_bits(r.u32()?);
    let regeneration_milliseconds = i32::from_le_bytes(r.take()?);
    let mana_milliseconds = i32::from_le_bytes(r.take()?);
    let [bank, locked, water_mode] = r.take::<3>()?;
    let push = (f32::from_bits(r.u32()?), f32::from_bits(r.u32()?));
    let air = read_air(r)?;
    let search_bad = !(heal_search.is_finite() && heal_search >= 0.0);
    let push_bad = !(push.0.is_finite() && push.1.is_finite());
    let regeneration_bad = !(0..=1000).contains(&regeneration_milliseconds)
        || !(0..=MANA_COUNTDOWN_MAX).contains(&mana_milliseconds);
    // A unit chained to itself would loop its walks (`crate::chains`).
    let itself = |link: u32| crate::chains::linked_id(link) == Some(unit.id);
    if (container != 0 && container == next) || itself(container) || itself(next) {
        return Err(LoadError::Malformed);
    }
    if search_bad || bank > 2 || push_bad {
        return Err(LoadError::Malformed);
    }
    if regeneration_bad {
        return Err(LoadError::Malformed);
    }
    if !matches!(
        water_mode,
        crate::water::ANYWHERE | crate::water::OFF_SHORE | crate::water::OFF_COAST
    ) {
        return Err(LoadError::Malformed);
    }
    if locked > 3 {
        return Err(LoadError::Malformed);
    }
    let (locked, deaf) = (locked & 1 != 0, locked & 2 != 0);
    assert!(!matches!(ferry, crate::transport::Ferry::Carried { .. }) || held, "off the map");
    assert!(garrison <= 1000, "a bounded count");
    assert!(bank <= 2 && heal_search >= 0.0, "checked above");
    assert!((0..=1000).contains(&regeneration_milliseconds), "at most a second to wait");
    assert!((0..=MANA_COUNTDOWN_MAX).contains(&mana_milliseconds), "checked above");
    assert!(push.0.is_finite() && push.1.is_finite(), "checked above");
    let unit = Unit {
        garrison,
        garrison_into,
        ferry,
        gate_open,
        boarded,
        container,
        next,
        heal_search,
        regeneration_milliseconds,
        mana_milliseconds,
        bank,
        push,
        locked,
        deaf,
        water_mode,
        ..air(unit)
    };
    Ok((unit, kept))
}

/// The two approach points a transport kept before version 304, for its unload goals to take
/// ([`take_ends`]); none when it kept none, as in every later save.
fn read_unload_points(r: &mut Reader<'_>) -> Result<Option<UnloadEnds>, LoadError> {
    let before = r.at;
    let water = (r.i32()?, r.i32()?);
    let shore = (r.i32()?, r.i32()?);
    assert_eq!(r.at - before, UNLOAD_POINTS_BYTES, "two points");
    let kept = (water, shore) != ((0, 0), (0, 0));
    assert!(kept || water == shore, "both unset");
    Ok(kept.then(|| UnloadEnds::new(water, shore)))
}

/// Gives an unload goal of a save before version 304 its transport's one pair of points.
fn take_ends(goal: &mut Goal, kept: UnloadEnds) {
    let was = *goal;
    if let Target::Unload { ends, .. } = &mut goal.target {
        *ends = kept;
    }
    assert_eq!(goal.player, was.player, "only the points change");
    assert_eq!(goal.attempts, was.attempts, "only the points change");
}

/// An airplane's flight time, airport, clearance and queue, and an airport's commands, as
/// `carriage` wrote them; applied to a unit by the function returned.
fn read_air(r: &mut Reader<'_>) -> Result<impl Fn(Unit) -> Unit, LoadError> {
    let (flight, ammunition, airport) = (r.u32()?, r.u32()?, r.u32()?);
    let [cleared, traffic] = r.take::<2>()?;
    let (traffic_since, registered) = (r.u32()?, r.u32()?);
    let sorties = [read_goal(r)?, read_goal(r)?, read_goal(r)?];
    let [timed] = r.take::<1>()?;
    let loaded = r.version() >= LOADED_VERSION && timed & LOADED_COMMANDS != 0;
    let loaded_commands = if loaded { r.take::<3>()? } else { [0; 3] };
    if loaded && loaded_commands == [0; 3] {
        return Err(LoadError::Malformed);
    }
    let made = r.version() >= GOALS_MADE_VERSION && timed & GOALS_MADE != 0;
    let goals_made = if made { [r.u32()?, r.u32()?, r.u32()?, r.u32()?] } else { [0; 4] };
    if made && goals_made == [0; 4] {
        return Err(LoadError::Malformed);
    }
    let timed = if loaded { timed & !LOADED_COMMANDS } else { timed };
    let timed = if made { timed & !GOALS_MADE } else { timed };
    if timed >> crate::rally_timers::TIMERS != 0 {
        return Err(LoadError::Malformed);
    }
    let mut rally_timers = [None; crate::rally_timers::TIMERS];
    for (_, timer) in (0..).zip(&mut rally_timers).filter(|(k, _)| timed >> k & 1 == 1) {
        *timer = Some((r.u32()?, r.u32()?));
    }
    let launch = Some(r.u32()?).filter(|l| *l != u32::MAX);
    // Far more stamps than airports ever join, so the next one never runs out.
    // Any flight time: triggers can add to a class's without end (`crate::attributes`).
    if cleared > 1 || traffic > 2 || registered > 1 << 30 {
        return Err(LoadError::Malformed);
    }
    // A queued airplane has its stamp, and only a queued one.
    if (traffic == 0) != (traffic_since == 0) {
        return Err(LoadError::Malformed);
    }
    r.queued = (traffic != 0).then_some((traffic, traffic_since));
    assert!(traffic <= 2, "no queue, landing or takeoff");
    assert!(cleared <= 1, "a flag");
    Ok(move |unit: Unit| Unit {
        flight_milliseconds: flight,
        ammunition,
        airport: Some(airport).filter(|a| *a != u32::MAX),
        cleared: cleared == 1,
        registered,
        sorties,
        loaded_commands,
        goals_made,
        rally_timers,
        launch,
        ..unit
    })
}

/// A unit's state with a transport (`transport::Ferry::words`): a carried unit must be held
/// off the map. One a calamity lifted there (`crate::displace`) can keep the boarding or
/// unloading it had begun.
fn read_ferry(r: &mut Reader<'_>, held: bool) -> Result<crate::transport::Ferry, LoadError> {
    use crate::transport::Ferry;
    let (tag, word) = (u8::from_le_bytes(r.take()?), r.u32()?);
    let ferry = Ferry::from_words(tag, word).ok_or(LoadError::Malformed)?;
    let carried = matches!(ferry, Ferry::Carried { .. });
    if carried && !held {
        return Err(LoadError::Malformed);
    }
    assert!(!carried || held, "a carried unit is off the map");
    assert!(r.at <= r.bytes.len(), "read inside the save");
    Ok(ferry)
}

fn read_path(r: &mut Reader<'_>, unit: Unit) -> Result<Unit, LoadError> {
    let mut waypoints = [(0u16, 0u16); WAYPOINTS_MAX];
    for waypoint in &mut waypoints {
        *waypoint = (u16::from_le_bytes(r.take()?), u16::from_le_bytes(r.take()?));
    }
    let (count, next) = (u8::from_le_bytes(r.take()?), u8::from_le_bytes(r.take()?));
    let mut lengths = [0.0f32; WAYPOINTS_MAX];
    for length in &mut lengths {
        *length = r.f32()?;
    }
    let waypoint_base = r.f32()?;
    let (at, x, y) = (u8::from_le_bytes(r.take()?), r.f32()?, r.f32()?);
    let near = (u8::from_le_bytes(r.take()?), r.f32()?, r.f32()?);
    let (order_code, head_on_until) = (u8::from_le_bytes(r.take()?), r.u32()?);
    if usize::from(count) > WAYPOINTS_MAX || usize::from(next) > WAYPOINTS_MAX {
        return Err(LoadError::Malformed);
    }
    let snapped = match at {
        u8::MAX => None,
        _ if usize::from(at) < WAYPOINTS_MAX && x.is_finite() && y.is_finite() => Some((at, x, y)),
        _ => return Err(LoadError::Malformed),
    };
    let snapped_near = match near {
        (u8::MAX, ..) => None,
        (at, x, y) if usize::from(at) < WAYPOINTS_MAX && x.is_finite() && y.is_finite() => {
            Some((at, x, y))
        }
        _ => return Err(LoadError::Malformed),
    };
    if lengths.iter().any(|l| !(l.is_finite() && *l >= 0.0)) || !waypoint_base.is_finite() {
        return Err(LoadError::Malformed);
    }
    assert!(usize::from(count) <= WAYPOINTS_MAX);
    assert!(usize::from(next) <= WAYPOINTS_MAX);
    let (waypoint_count, waypoint_next, waypoint_lengths) = (count, next, lengths);
    Ok(Unit {
        waypoints,
        waypoint_count,
        waypoint_next,
        waypoint_lengths,
        waypoint_base,
        snapped,
        snapped_near,
        order_code,
        head_on_until,
        ..unit
    })
}

/// The goals waiting behind the head of goal queue 0: a count, then each goal, nearest first.
/// None waits behind no head. They go into `room`; returns how many.
fn read_queued(r: &mut Reader<'_>, head: &Goal, room: &mut GoalRoom) -> Result<usize, LoadError> {
    let short = u8::from_le_bytes(r.take()?);
    let long = short == LONG_QUEUE && r.version() >= LONG_GOALS_VERSION;
    let count = usize::from(if long { u16::from_le_bytes(r.take()?) } else { u16::from(short) });
    if count > crate::behavior::QUEUED_MAX || (count > 0 && head.target == Target::None) {
        return Err(LoadError::Malformed);
    }
    for slot in &mut room.goals[..count] {
        *slot = read_goal(r)?;
        if !slot.is_some() {
            return Err(LoadError::Malformed);
        }
    }
    assert!(room.goals[..count].iter().all(Goal::is_some), "only goals wait");
    assert!(count <= crate::behavior::QUEUED_MAX, "a bounded queue");
    Ok(count)
}

/// The `count` waiting goals' points as [`queued_spots`] wrote them, into `room`; a gather's off the
/// map is refused (an attack's may lie off it, `World::point_off_the_map`).
fn read_queued_spots(
    r: &mut Reader<'_>,
    room: &mut GoalRoom,
    count: usize,
) -> Result<(), LoadError> {
    let mut pointed = 0usize;
    for (goal, spot) in room.goals[..count].iter().zip(&mut room.spots[..count]) {
        *spot = None;
        if !r.bool()? {
            continue;
        }
        let (x, y, z) = (r.f32()?, r.f32()?, r.f32()?);
        if !(x.is_finite() && y.is_finite() && z.is_finite()) {
            return Err(LoadError::Malformed);
        }
        let on_map = (0.0..1024.0).contains(&x) && (0.0..1024.0).contains(&y);
        if !on_map && matches!(goal.target, Target::Gather { .. }) {
            return Err(LoadError::Malformed);
        }
        *spot = Some((x, y, z));
        pointed += 1;
    }
    assert!(count <= crate::behavior::QUEUED_MAX, "a bounded queue");
    assert!(pointed <= count, "a point a goal at most");
    Ok(())
}

/// The lost point a patrol goal leads to (tag 19): its tile, which [`patrols_known`] keeps on
/// the map, and its height's bits.
fn read_lost_point(r: &mut Reader<'_>) -> Result<crate::patrol::LostPoint, LoadError> {
    let before = r.at;
    let half = |v: u32| u16::try_from(v).map_err(|_| LoadError::Malformed);
    let (tile, height) = ((half(r.u32()?)?, half(r.u32()?)?), r.u32()?);
    if !f32::from_bits(height).is_finite() {
        return Err(LoadError::Malformed);
    }
    assert_eq!(r.at, before + 12, "three words");
    assert!(r.at <= r.bytes.len(), "read inside the save");
    Ok(crate::patrol::LostPoint { tile, height })
}

/// A location goal's facing as [`goal`] writes it: the yaw's bits, then the flags (required, and
/// since version 162 engage).
fn read_facing(r: &mut Reader<'_>) -> Result<crate::behavior::Facing, LoadError> {
    let before = r.at;
    let yaw = f32::from_bits(r.u32()?);
    let [flags] = r.take::<1>()?;
    if !yaw.is_finite() || flags > 3 {
        return Err(LoadError::Malformed);
    }
    let (required, engage) = (flags & 1 == 1, flags & 2 == 2);
    let facing = crate::behavior::Facing::new(yaw, required).with_engage(engage);
    assert_eq!(facing.flags(), flags);
    assert_eq!(r.at - before, 5, "the yaw and the flags");
    Ok(facing)
}

/// The building a garrison's goal names that another holds (tag 22, version 347).
fn read_other(r: &mut Reader<'_>) -> Result<u32, LoadError> {
    let (id, rest) = (r.u32()?, (r.u32()?, r.u32()?));
    if !crate::units::names_unit(id) || rest != (0, 0) {
        return Err(LoadError::Malformed);
    }
    assert!(r.at >= 12, "three words read");
    assert!(r.at <= r.bytes.len(), "inside the save");
    Ok(id)
}

/// What a passenger's load keeps of its own (tag 21, version 315), with a `garrison`'s count
/// since version 347.
fn read_own_set(r: &mut Reader<'_>, garrison: bool) -> Result<crate::behavior::OwnSet, LoadError> {
    let reach = u16::try_from(r.u32()?).map_err(|_| LoadError::Malformed)?;
    let (left, rest) = (r.u32()?, r.u32()?);
    if left > 1 || rest != 0 && !garrison {
        return Err(LoadError::Malformed);
    }
    assert!(r.at >= 12, "three words read");
    assert!(r.at <= r.bytes.len(), "inside the save");
    Ok(crate::behavior::OwnSet { reach, left: left == 1, count: rest.checked_sub(1) })
}

fn read_goal(r: &mut Reader<'_>) -> Result<Goal, LoadError> {
    let (tag, a, b, player, attempts) =
        (u8::from_le_bytes(r.take()?), r.u32()?, r.u32()?, r.bool()?, u8::from_le_bytes(r.take()?));
    let half = |v: u32| u16::try_from(v).map_err(|_| LoadError::Malformed);
    let target = match tag {
        0 => Target::None,
        1 => Target::Location {
            x: half(a)?,
            y: half(b)?,
            point: crate::behavior::Point::Centre,
            facing: read_facing(r)?,
        },
        12 => {
            let (x, y) = (f32::from_bits(r.u32()?), f32::from_bits(r.u32()?));
            let z = f32::from_bits(r.u32()?);
            if !(x.is_finite() && y.is_finite() && z.is_finite()) {
                return Err(LoadError::Malformed);
            }
            let point = crate::behavior::Point::exact(x, y, z);
            Target::Location { x: half(a)?, y: half(b)?, point, facing: read_facing(r)? }
        }
        2 => Target::Unit { id: a, tile: (half(b >> 16)?, half(b & 0xffff)?) },
        3 | 4 | 10 => Target::Gather {
            resource: (a != u32::MAX).then_some(a),
            storage: (b != u32::MAX).then_some(b),
            mode: match tag {
                4 => crate::behavior::Mode::Storage,
                10 => crate::behavior::Mode::Waiting,
                _ => crate::behavior::Mode::Resource,
            },
        },
        5 if a == crate::behavior::NO_SITE || crate::units::names_unit(a) => Target::Build {
            site: a,
            repair: b & 1 == 1,
            work: crate::behavior::Work::from_word(b).ok_or(LoadError::Malformed)?,
            class: u16::from_le_bytes(r.take()?),
        },
        6 if b >> 28 == 0
            && crate::behavior::explore::near_grid((half(a >> 16)?, half(a & 0xffff)?)) =>
        {
            Target::Explore {
                x: half(a >> 16)?,
                y: half(a & 0xffff)?,
                window: half(b & 0xfff)?,
                modes: u8::try_from(b >> 12 & 3).expect("masked to two bits"),
                tried: half(b >> 14)?,
            }
        }
        7 | 19 => {
            let group = u8::try_from(a).map_err(|_| LoadError::Malformed)?;
            // The point's low byte, the two flags, then the rest of the point (version 347).
            let point = half((b >> 10) << 8 | b & 0xff)?;
            if usize::from(point) >= crate::patrol::POINTS_MAX {
                return Err(LoadError::Malformed);
            }
            let lost = if tag == 7 { None } else { Some(read_lost_point(r)?) };
            Target::Patrol { group, point, forward: b & 0x100 != 0, lost, unset: b & 0x200 != 0 }
        }
        // Before version 295 a heal kept no place, as the original's saves never do.
        8 if b <= crate::behavior::healers::ELAPSED_MAX => {
            Target::Heal { id: a, elapsed: b, place: [0; 3] }
        }
        18 if b <= crate::behavior::healers::ELAPSED_MAX => {
            let place = [r.u32()?, r.u32()?, r.u32()?];
            if !place.iter().all(|v| f32::from_bits(*v).is_finite()) {
                return Err(LoadError::Malformed);
            }
            Target::Heal { id: a, elapsed: b, place }
        }
        9 => Target::Ground { x: half(a)?, y: half(b)?, point: crate::behavior::Point::Centre },
        17 => {
            let (x, y) = (f32::from_bits(r.u32()?), f32::from_bits(r.u32()?));
            let z = f32::from_bits(r.u32()?);
            if !(x.is_finite() && y.is_finite() && z.is_finite()) {
                return Err(LoadError::Malformed);
            }
            Target::Ground {
                x: half(a)?,
                y: half(b)?,
                point: crate::behavior::Point::exact(x, y, z),
            }
        }
        11 => Target::Cast {
            target: a,
            x: half(b >> 20)?,
            y: half((b >> 8) & 0xfff)?,
            power: u8::try_from(b & 0xff).expect("masked to a byte"),
        },
        13 | 22 if b >> 17 == 0 => {
            let upgrade = u16::try_from(b & 0xffff).expect("masked to 16 bits");
            let other = if tag == 22 { Some(read_other(r)?) } else { None };
            Target::Garrison {
                count: a,
                upgrade: (upgrade != u16::MAX).then_some(upgrade),
                accepting: b >> 16 == 1,
                other,
            }
        }
        // A save before version 315 has no more of a passenger's load than its words.
        14 | 21 if b & 0xfe == 0 && crate::units::names_unit(a) => Target::Board {
            container: a,
            x: half(b >> 20)?,
            y: half((b >> 8) & 0xfff)?,
            garrison: b & 1 == 1,
            own: if tag == 21 {
                read_own_set(r, b & 1 == 1)?
            } else {
                crate::behavior::OwnSet::LISTED
            },
        },
        // A save before version 304 keeps the points beside the unit (`take_ends`).
        15 => {
            let tile = (half(a)?, half(b)?);
            Target::Unload { x: tile.0, y: tile.1, ends: UnloadEnds::both(tile) }
        }
        20 => {
            let ends = UnloadEnds::from_words([r.u32()?, r.u32()?]);
            if r.u32()? != 0 {
                return Err(LoadError::Malformed);
            }
            Target::Unload { x: half(a)?, y: half(b)?, ends }
        }
        16 => Target::Load {
            x: half(a >> 20)?,
            y: half((a >> 8) & 0xfff)?,
            passenger: (half(b >> 20)?, half((b >> 8) & 0xfff)?),
            reach: half((b & 0xff) << 8 | (a & 0xff))?,
        },
        _ => return Err(LoadError::Malformed),
    };
    let goal = Goal { target, player, attempts };
    if !goal.well_marked() {
        return Err(LoadError::Malformed);
    }
    assert!(tag <= crate::behavior::TAG_MAX, "a known goal tag");
    assert!(r.at <= r.bytes.len());
    Ok(goal)
}

/// A whole game's save: the world's ([`save`]), what its players remember of units lost to the
/// fog (`crate::remembered_saves`, presentation the simulation never reads) and, when its
/// scenario has triggers, theirs (`Triggers::save`), which live beside the world rather than in
/// it. Little-endian: [`GAME_MAGIC`], the world's save's length (`u32`), the memory's length
/// (`u32`, 0 for none), the world's save, the memory, then the triggers' save, absent for a game
/// without triggers.
pub const GAME_MAGIC: [u8; 4] = *b"EEGM";
/// The container's head: the magic and the two lengths.
const GAME_HEAD_BYTES: u32 = 12;

/// Writes `world` and its `triggers` into `out`; returns the bytes written, or how many it needs.
pub fn save_game(
    world: &World<'_>,
    triggers: Option<&crate::triggers::Triggers<'_>>,
    out: &mut [u8],
) -> Result<u32, SaveError> {
    let room = out.len();
    let written = save_game_remembering(world, triggers, &[], out)?;
    assert!(written >= GAME_HEAD_BYTES, "its head at least");
    assert!(crate::map::index(written) <= room, "inside the room given");
    Ok(written)
}

/// [`save_game`] with the players' memory of units lost to the fog (`crate::remembered`).
pub fn save_game_remembering(
    world: &World<'_>,
    triggers: Option<&crate::triggers::Triggers<'_>>,
    memory: &[crate::remembered::Remembered],
    out: &mut [u8],
) -> Result<u32, SaveError> {
    let out_length = out.len();
    let room = |at: u32| -> usize { out_length.min(crate::map::index(at)) };
    let start = room(GAME_HEAD_BYTES);
    // Each part counts its whole length even when it does not fit.
    let world_length = match save(world, &mut out[start..]) {
        Ok(length) | Err(SaveError::Small { needed: length }) => length,
    };
    let after_world = GAME_HEAD_BYTES.saturating_add(world_length);
    let memory_length = if memory.is_empty() {
        0
    } else {
        let at = room(after_world);
        match crate::remembered_saves::encode(memory, &mut out[at..]) {
            Ok(length) | Err(length) => length,
        }
    };
    let after = after_world.saturating_add(memory_length);
    let middle = room(after);
    let triggers_length = match triggers.map(|t| t.save(&mut out[middle..])) {
        None => 0,
        Some(Ok(length) | Err(SaveError::Small { needed: length })) => length,
    };
    let total = after.saturating_add(triggers_length);
    if crate::map::index(total) > out.len() {
        return Err(SaveError::Small { needed: total });
    }
    out[..4].copy_from_slice(&GAME_MAGIC);
    out[4..8].copy_from_slice(&world_length.to_le_bytes());
    out[8..12].copy_from_slice(&memory_length.to_le_bytes());
    assert!(world_length > GAME_HEAD_BYTES, "a world's save has its own head");
    assert_eq!(&out[12..16], &MAGIC, "the world's save follows the head");
    assert!(total >= after && after > world_length, "the parts in order");
    assert_eq!(triggers.is_some(), triggers_length > 0, "triggers write their state");
    Ok(total)
}

/// Restores a [`save_game`] save into `world` and `triggers`, built from the same scenario.
/// Both parts are checked before either changes, so a bad save leaves the game as it was. A
/// save with triggers does not load into a game without them, nor the other way round. A saved
/// memory is checked and passed over.
pub fn load_game(
    world: &mut World<'_>,
    triggers: Option<&mut crate::triggers::Triggers<'_>>,
    bytes: &[u8],
) -> Result<(), LoadError> {
    load_game_remembering(world, triggers, bytes, &mut []).map(|_| ())
}

/// The version a save was written by ([`VERSION`] loads its own alone), of a whole game's save
/// or a world's; none for anything else.
pub fn version_of(bytes: &[u8]) -> Option<u32> {
    let world = match bytes.get(..4) {
        Some(magic) if magic == GAME_MAGIC => bytes.get(crate::map::index(GAME_HEAD_BYTES)..)?,
        _ => bytes,
    };
    let version = world.strip_prefix(&MAGIC)?.first_chunk::<4>()?;
    assert!(world.len() >= 8, "a world's head");
    assert!(world.len() <= bytes.len(), "inside the save");
    Some(u32::from_le_bytes(*version))
}

/// [`load_game`], with the saved memory read into `memory` (as many as it holds) once the rest
/// has loaded; returns how many memories it kept.
pub fn load_game_remembering(
    world: &mut World<'_>,
    triggers: Option<&mut crate::triggers::Triggers<'_>>,
    bytes: &[u8],
    memory: &mut [crate::remembered::Remembered],
) -> Result<u32, LoadError> {
    if bytes.get(..4) != Some(&GAME_MAGIC[..]) {
        return Err(LoadError::NotASave);
    }
    let head = bytes.get(4..12).ok_or(LoadError::Truncated)?;
    let world_length = u32::from_le_bytes([head[0], head[1], head[2], head[3]]);
    let memory_length = u32::from_le_bytes([head[4], head[5], head[6], head[7]]);
    let end = GAME_HEAD_BYTES.checked_add(world_length).ok_or(LoadError::Malformed)?;
    let memory_end = end.checked_add(memory_length).ok_or(LoadError::Malformed)?;
    let world_bytes = bytes.get(12..crate::map::index(end)).ok_or(LoadError::Truncated)?;
    let memory_bytes = bytes
        .get(crate::map::index(end)..crate::map::index(memory_end))
        .ok_or(LoadError::Truncated)?;
    let rest = &bytes[crate::map::index(memory_end)..];
    assert_eq!(world_bytes.len(), crate::map::index(world_length), "the world's whole save");
    if memory_length > 0 && crate::remembered_saves::decode(memory_bytes, &mut []).is_none() {
        return Err(LoadError::Malformed);
    }
    match (triggers, rest.is_empty()) {
        (None, true) => load(world, world_bytes)?,
        (None, false) => return Err(LoadError::Trailing),
        (Some(_), true) => return Err(LoadError::Shape),
        (Some(triggers), false) => {
            let slots = world.player_count();
            check(world, world_bytes)?;
            if let Err(error) = triggers.check(rest) {
                world.set_player_slots(slots);
                return Err(error);
            }
            load(world, world_bytes)?;
            triggers.restore(rest)?;
            assert!(!rest.is_empty(), "the triggers' part was read");
        }
    }
    let kept = if memory_length == 0 {
        0
    } else {
        crate::remembered_saves::decode(memory_bytes, memory).expect("checked above")
    };
    assert_eq!(&bytes[..4], &GAME_MAGIC);
    assert!(crate::map::index(kept) <= memory.len(), "within the table");
    Ok(kept)
}

/// Each player's statistics' report times (`Statistics::reported`) and its civilization
/// record's points available and earned, flags and name (version 284), which the original's
/// saved game writes (`game::save_player`).
fn player_records(w: &mut Writer<'_>, world: &World<'_>) {
    let before = w.at;
    for slot in 0..PLAYER_COUNT_MAX {
        let player = u8::try_from(slot).expect("small");
        let reported = world.player_state(player).statistics.reported;
        reported.iter().for_each(|stamp| w.put(&stamp.to_le_bytes()));
        let record = world.civilizations.record(player);
        w.put(&record.available.to_le_bytes());
        w.put(&record.total.to_le_bytes());
        w.put(&[u8::from(record.points_untouched), u8::from(record.unchanged)]);
        let name = record.name();
        w.put(&u16::try_from(name.len()).expect("a bounded name").to_le_bytes());
        name.chunks(8).for_each(|piece| w.put(piece));
    }
    let fixed = PLAYER_COUNT_MAX * PLAYER_RECORD_BYTES_UNNAMED;
    assert!(w.at - before >= fixed, "every player's records");
}

/// What [`player_records`] wrote; an older save keeps the report times at 0 and the records as
/// their codes make them.
fn read_player_records(
    world: &mut World<'_>,
    r: &mut Reader<'_>,
    (write, version): (bool, u32),
) -> Result<(), LoadError> {
    if version < 284 {
        return Ok(());
    }
    for slot in 0..PLAYER_COUNT_MAX {
        let player = u8::try_from(slot).expect("small");
        let mut reported = [0u32; crate::statistics::STATISTIC_COUNT];
        for stamp in &mut reported {
            *stamp = r.u32()?;
        }
        let (available, total) = (i32::from_le_bytes(r.take()?), i32::from_le_bytes(r.take()?));
        let [untouched, unchanged] = r.take::<2>()?;
        if untouched > 1 || unchanged > 1 {
            return Err(LoadError::Malformed);
        }
        let length = u16::from_le_bytes(r.take()?);
        if usize::from(length) > crate::civilization_record::NAME_BYTES_MAX {
            return Err(LoadError::Malformed);
        }
        let start = r.at;
        let name = r.bytes.get(start..start + usize::from(length)).ok_or(LoadError::Truncated)?;
        r.at += usize::from(length);
        if write {
            world.player_state_mut(player).statistics.reported = reported;
            let codes = world.civilizations.record(player).powers();
            let record = crate::civilization_record::Record::restored(
                codes.iter().copied(),
                (available, total),
                (untouched == 1, unchanged == 1),
                name,
            );
            world.civilizations.keep(player, &record);
        }
    }
    assert!(r.at <= r.bytes.len(), "read inside the save");
    assert!(version >= 284, "a save that has them");
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests {
    extern crate std;
    use super::*;
    use crate::world::tests::Fixture;
    use std::vec;

    /// The bytes of each player's count of the units that keep it in (version 287), after every
    /// section an older save lacks, and the counts of the farms in the wind (version 293), of
    /// the buildings that count builders past the goals (version 299), of the farms whose
    /// ground is kept (version 300), of the containers that wait for their dead (version
    /// 301) and of the airplanes queued (version 305), none.
    const KEEPERS: usize = 4 * PLAYER_COUNT_MAX + 20;

    /// An upgrade's time left is a float from version 275 on (`EEPlayer::UpdateUpkeep`
    /// 0055c802) and was whole milliseconds before: each is read as it was written, and a time
    /// past an hour, negative or not a number is refused.
    #[test]
    fn an_upgrade_timer_is_read_by_its_version() {
        let read = |left: u32, version| {
            let mut bytes = [0u8; 16 + crate::upgrades::QUEUE_MAX + 5];
            bytes[16 + crate::upgrades::QUEUE_MAX + 1..].copy_from_slice(&left.to_le_bytes());
            let mut changed = Class::default();
            let mut reader = Reader { bytes: &bytes, at: 0, checks: None, queued: None, far: None };
            read_upgrades(&mut reader, &mut changed, version)?;
            assert_eq!(reader.at, bytes.len(), "read whole");
            Ok::<f32, LoadError>(changed.upgrade_milliseconds)
        };
        assert_eq!(read(1250, 274).unwrap(), 1250.0);
        assert_eq!(read(1187.5f32.to_bits(), 275).unwrap(), 1187.5);
        for refused in [3_600_001.0f32, -1.0, f32::NAN] {
            assert!(read(refused.to_bits(), 275).is_err(), "{refused}");
        }
        assert!(read(u32::MAX, 274).is_err(), "more than an hour");
    }

    /// A save of before version 298 whose world had more slots than the one it is loaded into is
    /// loaded with its own; a later one, and one cut short, leave the world its slots.
    #[test]
    fn an_older_save_brings_its_empty_slots() {
        let (mut first, mut second) = (Fixture::new(), Fixture::new());
        (first.players, second.players) = (4, 4);
        let mut played = first.world(9);
        played.spawn(1, 1, 5.5, 6.5, None).unwrap();
        let mut bytes = vec![0u8; 1 << 20];
        let length = save(&played, &mut bytes).unwrap() as usize;
        // The map has room for every slot's sight, as the app's does (`SIGHT_PLAYERS`).
        let mut loaded = second.world(1);
        loaded.set_player_slots(3);
        assert_eq!(load(&mut loaded, &bytes[..length]), Err(LoadError::Shape));
        // A save of version 297 has not the sections of versions 299 to 301 and 305, four empty counts.
        let mut tail = vec![0u8; 1 << 20];
        let mut w = Writer { out: &mut tail, at: 0 };
        last_sections(&mut w, &played);
        let end = length - w.at;
        let mut older = without_fog_images(&played, &bytes[..length]);
        assert_eq!(older.drain(end - 16..end).as_slice(), [0; 16], "nothing kept");
        older[4..8].copy_from_slice(&297u32.to_le_bytes());
        assert!(load(&mut loaded, &older[..length / 2]).is_err(), "cut short");
        assert_eq!(loaded.player_count(), 3, "as it was");
        load(&mut loaded, &older).unwrap();
        assert_eq!(loaded.player_count(), 4, "the save's own");
        // Written again it is the first save, under the present version.
        let mut again = vec![0u8; 1 << 20];
        let written = save(&loaded, &mut again).unwrap() as usize;
        assert_eq!(again[..written], bytes[..length], "all the save holds");
    }

    /// A fight and an economy saved mid-game and loaded into a fresh world run on in step with
    /// the original; every cut of the save, and a bad shape, is an error.
    #[test]
    fn a_saved_game_runs_on_exactly() {
        let (mut first, mut second) = (Fixture::new(), Fixture::new());
        let mut played = first.world(9);
        for (owner, x) in [(0u8, 5.5f32), (1, 7.5)] {
            played.spawn(owner, 1, x, 6.5, None).unwrap();
        }
        played.spawn(0, 2, 4.5, 4.5, None).unwrap();
        played.set_war(0, 1, true);
        played.set_war(1, 0, true);
        played.set_stockpile(0, [0, 0, 7, 8, 9, 0, 0]);
        for _ in 0..37 {
            played.step();
        }
        let mut bytes = vec![0u8; 1 << 20];
        let length = save(&played, &mut bytes).unwrap() as usize;
        let needed = u32::try_from(length).unwrap();
        assert_eq!(save(&played, &mut bytes[..8]), Err(SaveError::Small { needed }));
        let mut loaded = second.world(1);
        load(&mut loaded, &bytes[..length]).unwrap();
        crate::digest::assert_alike(&loaded, &played);
        for _ in 0..200 {
            played.step();
            loaded.step();
            crate::digest::assert_alike(&loaded, &played);
        }
        let mut third = Fixture::new();
        let mut untouched = third.world(1);
        let before = untouched.checksum();
        for cut in (0..length).step_by(97) {
            assert!(load(&mut untouched, &bytes[..cut]).is_err(), "{cut}");
        }
        assert_eq!(untouched.checksum(), before, "a bad save changes nothing");
        bytes[8] ^= 1;
        assert_eq!(load(&mut untouched, &bytes[..length]), Err(LoadError::Shape));
    }

    /// A save made by a build with less room, for classes, slots and projectiles' places, is read
    /// by this one, and runs on in step: no room a save states is compared with this build's, only
    /// asked to fit. One made with more classes or places than there is room for is refused.
    #[test]
    fn a_save_made_with_smaller_rooms_is_read() {
        const FEWER: usize = 100;
        let (mut first, mut second) = (Fixture::new(), Fixture::new());
        let classes = first.classes.len();
        second.classes.resize(classes + 3, Class::default());
        second.make_room(300);
        let mut played = first.world(9);
        for (owner, x) in [(0u8, 5.5f32), (1, 7.5)] {
            played.spawn(owner, 1, x, 6.5, None).unwrap();
        }
        played.set_war(0, 1, true);
        (0..20).for_each(|_| played.step());
        let mut bytes = vec![0u8; 1 << 20];
        let length = save(&played, &mut bytes).unwrap() as usize;
        bytes.truncate(length);
        // The places, said in the shape, and the free ones after the list, the last leading them.
        let places = crate::unit_list::PROJECTILE_PLACES;
        let word = |value: usize| u32::try_from(value).unwrap().to_le_bytes();
        let last: vec::Vec<u8> =
            (1..=4).flat_map(|at| u16::try_from(places - at).unwrap().to_le_bytes()).collect();
        let free = (4..length).find(|at| bytes[*at..].starts_with(&last)).unwrap();
        let count = u32::from_le_bytes(bytes[free - 4..free].try_into().unwrap()) as usize;
        let mut fewer = bytes.clone();
        fewer[free - 4..free].copy_from_slice(&word(count - FEWER));
        fewer.drain(free..free + 2 * FEWER);
        // The fourth word of the shape, after the magic and the version.
        let said = 8 + 4 * 3;
        assert_eq!(fewer[said..said + 4], word(places), "the places said");
        fewer[said..said + 4].copy_from_slice(&word(places - FEWER));
        let mut loaded = second.world(1);
        load(&mut loaded, &fewer).unwrap();
        assert_eq!(loaded.unit_list.free_places().len(), count, "every place there is now");
        assert_eq!(loaded.unit_count, played.unit_count, "the same units");
        for _ in 0..100 {
            played.step();
            loaded.step();
        }
        assert_eq!(loaded.random_state(), played.random_state(), "in step");
        let place = |world: &World<'_>| {
            world.units().iter().map(|u| (u.x, u.y, u.hit_points)).collect::<vec::Vec<_>>()
        };
        assert_eq!(place(&loaded), place(&played), "in step");
        bytes[said..said + 4].copy_from_slice(&word(places + 1));
        assert!(load(&mut played, &bytes).is_err(), "more places than there is room for");
        let mut again = vec![0u8; 1 << 20];
        let length = save(&loaded, &mut again).unwrap() as usize;
        assert_eq!(load(&mut played, &again[..length]), Err(LoadError::Shape), "more classes");
    }

    /// The length of an empty world's save, with its version. Many tables are saved whole, at the
    /// size of their room, with no count before them, so giving one more room moves all that
    /// follows it and every older save reads wrongly. When this fails, raise [`VERSION`], read the
    /// older layout under the older number, and only then write the new length here.
    #[test]
    fn a_table_saved_whole_changes_size_only_with_the_version() {
        let mut fixture = Fixture::new();
        let world = fixture.world(1);
        let mut bytes = vec![0u8; 1 << 20];
        let length = save(&world, &mut bytes).unwrap();
        assert_eq!((VERSION, length), (348, 332_422), "see this test's comment");
        assert_eq!(world.unit_count, 0, "an empty world");
    }

    /// A save loaded back into the game it was made in, which has since made units, gives the very
    /// world a machine that starts from the save has: nothing of the later units is left.
    #[test]
    fn a_load_leaves_nothing_of_the_units_made_since() {
        let digest = |world: &World<'_>| crate::digest::Digest::of(world);
        let mut fixture = Fixture::new();
        let mut world = fixture.world(5);
        world.spawn(1, 1, 5.5, 5.5, None).unwrap();
        let mut bytes = vec![0; 1 << 20];
        let length = save(&world, &mut bytes).unwrap() as usize;
        for x in 0..3u8 {
            world.spawn(1, 1, 7.5 + f32::from(x), 7.5, None).unwrap();
        }
        world.step();
        assert_eq!(world.unit_count, 4, "three more");
        load(&mut world, &bytes[..length]).unwrap();
        let mut other = Fixture::new();
        let mut fresh = other.world(5);
        load(&mut fresh, &bytes[..length]).unwrap();
        assert_eq!(world.unit_count, 1, "the one saved");
        let apart: vec::Vec<_> = digest(&world).differing(&digest(&fresh)).collect();
        assert!(apart.is_empty(), "{apart:?}");
    }

    /// A game loaded over one going on takes its place, though orders wait there for the next
    /// tick, as a computer player's nearly always do; the save's own waiting order comes back,
    /// and both run on alike. A save cut short leaves the game going on, its orders waiting.
    #[test]
    fn a_game_loads_over_one_whose_orders_wait() {
        let mut fixture = Fixture::new();
        let mut played = fixture.world(9);
        let id = played.spawn(1, 1, 5.5, 6.5, None).unwrap();
        let unit = played.index_of(id).unwrap();
        let walk = |tick, sequence, goal| Command {
            tick,
            player: 1,
            sequence,
            action: Action::Move { unit, goal },
        };
        played.submit(walk(3, 0, (9, 6))).unwrap();
        let mut bytes = vec![0u8; 1 << 20];
        let length = save_game(&played, None, &mut bytes).unwrap() as usize;
        let mut second = Fixture::new();
        let mut expected = second.world(1);
        load_game(&mut expected, None, &bytes[..length]).unwrap();
        for _ in 0..10 {
            played.step();
        }
        let waiting = [walk(10, 0, (2, 2)), walk(12, 1, (3, 3))];
        waiting.iter().for_each(|c| played.submit(*c).unwrap());
        assert!(load_game(&mut played, None, &bytes[..length - 1]).is_err(), "cut short");
        assert_eq!(played.pending_commands(), waiting, "the game going on is as it was");
        load_game(&mut played, None, &bytes[..length]).unwrap();
        assert_eq!(played.pending_commands(), [walk(3, 0, (9, 6))], "the save's own order");
        for _ in 0..40 {
            crate::digest::assert_alike(&played, &expected);
            played.step();
            expected.step();
        }
    }

    /// A chat line said, and one waiting for its tick, longer than a field is, are saved and loaded back: the
    /// line's bytes are written one at a time, so that any length up to the limit fits.
    #[test]
    fn a_waiting_chat_line_survives_a_save() {
        let (mut first, mut second) = (Fixture::new(), Fixture::new());
        let mut played = first.world(9);
        let text = [b'a'; crate::chat::LINE_BYTES_MAX];
        // A line said this tick fills the world's chat buffer, which the save keeps too.
        let said = crate::chat::Line::new(&text[..40]).unwrap();
        let now = Command { tick: 0, player: 1, sequence: 0, action: Action::Chat { line: said } };
        played.submit(now).unwrap();
        played.step();
        for (sequence, length) in [0u32, 1, 8, 9, 63, 64].into_iter().enumerate() {
            let line = crate::chat::Line::new(&text[..length as usize]).unwrap();
            let action = Action::Chat { line };
            let tick = 5 + u32::try_from(sequence).unwrap();
            let command = Command { tick, player: 1, sequence: 0, action };
            played.submit(command).unwrap();
        }
        let mut bytes = vec![0u8; 1 << 20];
        let length = save(&played, &mut bytes).unwrap() as usize;
        let mut loaded = second.world(1);
        load(&mut loaded, &bytes[..length]).unwrap();
        assert_eq!(loaded.pending_commands(), played.pending_commands(), "every line came back");
        assert_eq!(loaded.pending_commands().len(), 6);
        for _ in 0..12 {
            played.step();
            loaded.step();
            crate::digest::assert_alike(&loaded, &played);
        }
    }

    /// Two town centres with long production queues, grown in turn so their items lie apart in
    /// the arena (`crate::queues`), saved mid-production and loaded into a fresh world: every
    /// queue reads back item for item, the worlds compare field by field, and they run on in
    /// step as the queues drain and grow again.
    #[test]
    fn long_production_queues_survive_a_save() {
        let (mut first, mut second) = (Fixture::new(), Fixture::new());
        let mut played = first.world(9);
        played.set_stockpile(1, [0, 0, 1 << 24, 1 << 24, 1 << 24, 1 << 24, 1 << 24]);
        let centers = [
            played.spawn(1, 4, 3.5, 3.5, None).unwrap(),
            played.spawn(1, 4, 8.5, 8.5, None).unwrap(),
        ];
        for round in 0..70 {
            played.order_train(1, centers[round % 2], 2);
        }
        played.order_research(1, centers[1], 9100);
        for _ in 0..30 {
            played.step();
        }
        let lengths = centers.map(|c| played.unit(c).unwrap().queue_length);
        assert!(lengths.iter().all(|l| *l > 30), "both far past five: {lengths:?}");
        let mut bytes = vec![0u8; 1 << 20];
        let length = save(&played, &mut bytes).unwrap() as usize;
        let mut loaded = second.world(1);
        load(&mut loaded, &bytes[..length]).unwrap();
        for center in centers {
            let queues = (played.unit(center).unwrap(), loaded.unit(center).unwrap());
            assert_eq!(played.queue(queues.0), loaded.queue(queues.1), "item for item");
        }
        assert_eq!(compare::differences(&played, &loaded, &mut |_, _| {}), 0, "the same world");
        for tick in 0..400u32 {
            if tick % 50 == 0 {
                for world in [&mut played, &mut loaded] {
                    world.order_train(1, centers[0], 2);
                }
            }
            played.step();
            loaded.step();
            crate::digest::assert_alike(&loaded, &played);
        }
    }

    /// Goal queues of lengths about a byte's end, and one as long as a unit may hold, are kept
    /// whole by a save.
    #[test]
    fn long_goal_queues_survive_a_save() {
        use crate::behavior::{Goal, Target};
        let (mut first, mut second) = (Fixture::sized(32), Fixture::sized(32));
        let mut played = first.world(9);
        let lengths = [(254u16, 28.5), (255, 30.5), (256, 32.5), (16_383, 34.5)];
        assert_eq!(usize::from(lengths[3].0), crate::behavior::QUEUED_MAX, "the longest");
        let ids = lengths.map(|(n, x)| {
            let id = played.spawn(1, 1, x, 32.5, None).unwrap();
            let index = played.index_of(id).unwrap();
            let goal = |n: u16| {
                let target = Target::location(16 + n % 32, 16 + n / 32 % 32);
                Goal { target, player: true, attempts: 0 }
            };
            played.unit_mut(index).goal = goal(1);
            for at in 0..n {
                // Points at both ends, whose places the checksum takes in.
                let spot = (at < 3 || at + 3 > n).then_some((f32::from(at % 64), 20.5, 0.0));
                played.goal_push_back(index, goal(at), spot);
            }
            id
        });
        let mut bytes = vec![0u8; 1 << 22];
        let length = save(&played, &mut bytes).unwrap() as usize;
        let mut loaded = second.world(1);
        load(&mut loaded, &bytes[..length]).unwrap();
        for (id, (n, _)) in ids.iter().zip(lengths) {
            let queues = (played.unit(*id).unwrap(), loaded.unit(*id).unwrap());
            assert_eq!(loaded.goals_queued(queues.1).len(), usize::from(n), "every goal");
            assert_eq!(played.goals_queued(queues.0), loaded.goals_queued(queues.1), "in order");
            assert_eq!(played.spots_queued(queues.0), loaded.spots_queued(queues.1), "pointed");
        }
        assert_eq!(loaded.checksum(), played.checksum(), "one world");
    }

    /// A catapult bombarding the ground, saved with a shot in flight, loads into a world that
    /// runs on in step: the order, the ground shot's point and its due tick are all kept.
    #[test]
    fn a_bombardment_survives_a_save() {
        let prepare = |fixture: &mut Fixture| {
            fixture.classes[1].range = 3.0;
            fixture.classes[1].projectile = 3;
            fixture.classes[1].area_effect = 1.0;
            fixture.classes[1].can_attack_ground = true;
            fixture.classes[3].acceleration = 2.0;
        };
        let (mut first, mut second) = (Fixture::new(), Fixture::new());
        prepare(&mut first);
        prepare(&mut second);
        let mut played = first.world(9);
        let catapult = played.spawn(1, 1, 4.5, 6.5, None).unwrap();
        played.reloaded(catapult);
        played.spawn(0, 2, 6.5, 6.5, None).unwrap();
        let action = Action::AttackGround { unit: catapult, tile: (6, 6) };
        played.submit(Command { tick: 0, player: 1, sequence: 0, action }).unwrap();
        for _ in 0..3 {
            played.step();
        }
        assert_eq!(played.shots().len(), 1, "a shot in flight");
        assert_eq!(played.shots()[0].target, crate::shots::GROUND, "at the ground");
        let mut bytes = vec![0u8; 1 << 20];
        let length = save(&played, &mut bytes).unwrap() as usize;
        let mut loaded = second.world(1);
        load(&mut loaded, &bytes[..length]).unwrap();
        assert_eq!(loaded.shots(), played.shots(), "the shot as it flew");
        assert_eq!(loaded.unit(catapult).unwrap().order, Order::AttackGround { point: (6, 6) });
        for _ in 0..100 {
            played.step();
            loaded.step();
            crate::digest::assert_alike(&loaded, &played);
        }
    }

    /// A rally at a clicked point and an attack on the ground at one (version 235) are saved, and
    /// count in the checksum.
    #[test]
    fn clicked_points_are_saved() {
        use crate::behavior::Point;
        let (mut first, mut second) = (Fixture::new(), Fixture::new());
        let mut played = first.world(9);
        let unit = played.spawn(1, 1, 4.5, 6.5, None).unwrap();
        let index = played.index_of(unit).unwrap();
        let before = played.checksum();
        let point = Point::exact(6.25, 7.5, 1.5);
        let goal = Goal { target: Target::Ground { x: 6, y: 7, point }, ..Goal::default() };
        played.unit_mut(index).sorties[2] = goal;
        let aimed = played.checksum();
        assert_ne!(aimed, before, "a place on the ground counts");
        let rally = crate::rally::Rally::at((6.25f32.to_bits(), 7.5f32.to_bits())).unwrap();
        assert_eq!(crate::rally::Rally::from_words(rally.words()), Some(rally));
        // A scenario's goal holds a height too.
        let (tag, x, y, _) = rally.words();
        let raised = crate::rally::Rally::from_words((tag, x, y, 0.5f32.to_bits())).unwrap();
        assert_eq!(raised.words().3, 0.5f32.to_bits(), "the height kept");
        assert!(played.unit_mut(index).rally.push(rally), "room");
        assert_ne!(played.checksum(), aimed, "and the rally");
        // When an Airport's goals were made is saved, and shows in no checksum.
        let hashed = played.checksum();
        played.unit_mut(index).goals_made = [0, 250, 7000, 1];
        assert_eq!(played.checksum(), hashed, "for the view alone");
        let mut bytes = vec![0u8; 1 << 20];
        let length = save(&played, &mut bytes).unwrap() as usize;
        let mut loaded = second.world(1);
        load(&mut loaded, &bytes[..length]).unwrap();
        assert_eq!(loaded.unit(unit).unwrap().sorties[2], goal, "the place");
        assert_eq!(loaded.unit(unit).unwrap().goals_made, [0, 250, 7000, 1], "the times");
        assert_eq!(loaded.unit(unit).unwrap().rally.first(), Some(rally));
        crate::digest::assert_loaded(&loaded, &mut played);
    }

    /// A passenger's waiting load (`Target::Board`, tag 21) writes and reads back for a
    /// transport and a garrison at the map's far corner; a word with a stray bit is refused.
    #[test]
    fn waiting_loads_read_back() {
        for (garrison, count) in [(false, None), (true, None), (true, Some(0)), (true, Some(60))] {
            let own = crate::behavior::OwnSet { reach: 0xfffe, left: true, count };
            let target = Target::Board { container: 0x0400_1278, x: 511, y: 4, garrison, own };
            let written = Goal { target, player: true, attempts: 0 };
            let mut out = [0u8; 32];
            let mut w = Writer { out: &mut out, at: 0 };
            goal(&mut w, &written);
            let length = w.at;
            let read = read_goal(&mut Reader {
                bytes: &out[..length],
                at: 0,
                checks: None,
                queued: None,
                far: None,
            });
            assert_eq!(read, Ok(written), "garrison {garrison}");
        }
        for other in [None, Some(0x0400_1278)] {
            let target = Target::Garrison { count: 60, upgrade: Some(41), accepting: true, other };
            let written = Goal { target, player: false, attempts: 0 };
            let mut out = [0u8; 32];
            let mut w = Writer { out: &mut out, at: 0 };
            goal(&mut w, &written);
            let length = w.at;
            let read = read_goal(&mut Reader {
                bytes: &out[..length],
                at: 0,
                checks: None,
                queued: None,
                far: None,
            });
            assert_eq!(read, Ok(written), "the building's own goal, on {other:?}");
        }
        let (_, a, b) = Target::Board {
            container: 7,
            x: 1,
            y: 2,
            garrison: false,
            own: crate::behavior::OwnSet::LISTED,
        }
        .words();
        let older = |b: u32| {
            let mut bytes = vec![14u8];
            bytes.extend_from_slice(&a.to_le_bytes());
            bytes.extend_from_slice(&b.to_le_bytes());
            bytes.extend_from_slice(&[1, 0]);
            bytes
        };
        let bytes = older(b);
        let read =
            read_goal(&mut Reader { bytes: &bytes, at: 0, checks: None, queued: None, far: None });
        let own = crate::behavior::OwnSet::LISTED;
        let target = Target::Board { container: 7, x: 1, y: 2, garrison: false, own };
        assert_eq!(read.map(|goal| goal.target), Ok(target), "a save before version 315");
        let bytes = older(b | 2);
        let refused =
            read_goal(&mut Reader { bytes: &bytes, at: 0, checks: None, queued: None, far: None });
        assert_eq!(refused, Err(LoadError::Malformed), "a stray bit");
    }

    /// A heal goal keeps where its patient stood when it was made (tag 18); the 8 of a save
    /// before version 295 reads with the place at 0, as a goal loaded from the original's saves
    /// has it (`EEUGHealUnit` 00612a45), and a place that is no number is refused.
    #[test]
    fn a_heal_goals_place_is_saved() {
        let place = [6.25f32, 7.5, 1.5].map(f32::to_bits);
        let heal = |place| Goal {
            target: Target::Heal { id: 0x0100_0009, elapsed: 850, place },
            player: true,
            attempts: 0,
        };
        let written = |target: &Goal| {
            let mut out = [0u8; 32];
            let mut w = Writer { out: &mut out, at: 0 };
            goal(&mut w, target);
            let length = w.at;
            out[..length].to_vec()
        };
        let read = |bytes: &[u8]| {
            read_goal(&mut Reader { bytes, at: 0, checks: None, queued: None, far: None })
        };
        let bytes = written(&heal(place));
        assert_eq!(bytes.len(), 23, "a tag, two words, two bytes and the place");
        assert_eq!(read(&bytes), Ok(heal(place)), "kept");
        let mut older = bytes[..11].to_vec();
        older[0] = 8;
        assert_eq!(read(&older), Ok(heal([0; 3])), "an older save's");
        let broken = written(&heal([f32::NAN.to_bits(), 0, 0]));
        assert_eq!(read(&broken), Err(LoadError::Malformed), "no place");
    }

    /// Damaged transport states are refused: an unknown tag, a carried unit that is on the map,
    /// and a cut record; good ones read, with those of a unit lifted while boarding or unloading.
    #[test]
    fn malformed_transport_states_are_refused() {
        let read = |tag: u8, word: u32, held: bool| {
            let mut bytes = vec![tag];
            bytes.extend_from_slice(&word.to_le_bytes());
            read_ferry(
                &mut Reader { bytes: &bytes, at: 0, checks: None, queued: None, far: None },
                held,
            )
        };
        use crate::transport::Ferry;
        assert_eq!(read(2, 9, true), Ok(Ferry::Carried { transport: 9 }), "carried and held");
        assert_eq!(read(1, 9, false), Ok(Ferry::Boarding { transport: 9 }), "boarding");
        assert_eq!(read(0, 0, true), Ok(Ferry::None), "held for another reason");
        assert_eq!(read(9, 0, false), Err(LoadError::Malformed), "an unknown tag");
        assert_eq!(read(2, 9, false), Err(LoadError::Malformed), "carried on the map");
        assert_eq!(read(1, 9, true), Ok(Ferry::Boarding { transport: 9 }), "lifted, boarding");
        assert!(read(4, 3, true).is_ok(), "lifted while unloading");
        let cut = read_ferry(
            &mut Reader { bytes: &[2, 9, 0], at: 0, checks: None, queued: None, far: None },
            true,
        );
        assert!(cut.is_err(), "a cut record");
    }

    /// An unload goal keeps its two approach points (tag 20), off the map too; a save before
    /// version 304 has the goal without them (tag 15), and it takes its transport's pair.
    #[test]
    fn an_unload_goal_keeps_its_own_points() {
        let read = |bytes: &[u8]| {
            read_goal(&mut Reader { bytes, at: 0, checks: None, queued: None, far: None })
        };
        let ends = UnloadEnds::new((55, 63), crate::unload_approach::NONE);
        let target = Target::Unload { x: 54, y: 62, ends };
        let written = Goal { target, player: true, attempts: 2 };
        let mut out = [0u8; 23];
        goal(&mut Writer { out: &mut out, at: 0 }, &written);
        assert_eq!(read(&out), Ok(written));
        out[19] = 1;
        assert_eq!(read(&out), Err(LoadError::Malformed), "a third word that says nothing");
        let mut older = read(&[15, 54, 0, 0, 0, 62, 0, 0, 0, 1, 2]).unwrap();
        take_ends(&mut older, ends);
        assert_eq!(older, written, "the transport's pair");
        let mut kept = [0u8; 16];
        let points = |bytes: &[u8]| {
            read_unload_points(&mut Reader { bytes, at: 0, checks: None, queued: None, far: None })
                .unwrap()
        };
        assert_eq!(points(&kept), None, "nothing kept beside the unit");
        kept[0] = 55;
        assert_eq!(points(&kept), Some(UnloadEnds::new((55, 0), (0, 0))));
    }

    /// Damaged patrol records are refused: a group slot past the table, slots out of order, an
    /// empty group, an owner past the slots, a point off the map, a goal's stray bits, and a
    /// goal naming a group that is not live or a point it does not have.
    #[test]
    #[allow(clippy::large_stack_arrays, reason = "one test's groups")]
    fn malformed_patrols_are_refused() {
        let mut fixture = Fixture::new();
        let world = fixture.world(1);
        let read = |bytes: &[u8]| {
            read_patrols(
                &world,
                &mut Reader { bytes, at: 0, checks: None, queued: None, far: None },
                279,
            )
        };
        let good = [1, 0, 0, 0, 5, 1, 1, 1, 3, 0, 4, 0, 9, 0, 0, 1, 0, 0];
        let groups = read(&good).unwrap();
        assert!(groups[5].live && groups[5].closed && groups[5].count == 1);
        let point = groups.points(5)[0];
        assert_eq!((point.tile, point.id, point.killed), ((3, 4), 0x0100_0009, false));
        for (at, value) in [(4, 254), (7, 0), (5, 200), (6, 4), (8, 12), (0, 255), (16, 2)] {
            let mut bad = good;
            bad[at] = value;
            assert_eq!(read(&bad), Err(LoadError::Malformed), "byte {at} as {value}");
        }
        // A town's group left with no point, which version 323 brought.
        let emptied = |version: u32, flags: u8| {
            let bytes = [1, 0, 0, 0, 5, 1, flags, 0, 0, 0, 0, 0, 0, 0, 0, 0];
            let mut r = Reader { bytes: &bytes, at: 0, checks: None, queued: None, far: None };
            read_patrols(&world, &mut r, version)
        };
        let empty = emptied(323, 3).unwrap();
        assert!(empty[5].live && empty[5].town && empty[5].count == 0, "read as written");
        assert_eq!(emptied(323, 1), Err(LoadError::Malformed), "a player's group has points");
        assert_eq!(emptied(322, 3), Err(LoadError::Malformed), "none before");
        let twice = [
            2, 0, 0, 0, 5, 1, 0, 1, 3, 0, 4, 0, 9, 0, 0, 1, 0, 0, 5, 1, 0, 1, 3, 0, 4, 0, 9, 0, 0,
            1, 0, 0,
        ];
        assert_eq!(read(&twice), Err(LoadError::Malformed), "a slot twice");
        let goal = |b: u32| {
            let mut bytes = vec![7u8, 5, 0, 0, 0];
            bytes.extend_from_slice(&b.to_le_bytes());
            bytes.extend_from_slice(&[1, 0]);
            read_goal(&mut Reader { bytes: &bytes, at: 0, checks: None, queued: None, far: None })
        };
        assert_eq!(goal(1 << 31), Err(LoadError::Malformed), "bits that say nothing");
        assert_eq!(goal(0x3f << 10), Err(LoadError::Malformed), "a point past the store");
        let far = goal(5 | 1 << 8 | 1 << 10).unwrap().target;
        assert!(matches!(far, Target::Patrol { point: 261, forward: true, .. }), "{far:?}");
        assert!(!patrols_known(
            &Unit { goal: goal(1 << 10).unwrap(), alive: true, ..Unit::default() },
            &[],
            (&groups, 8)
        ));
        // The groups as they are written now: a count of two bytes, and each point's killed byte.
        let now = |count: u16, killed: u8| {
            let mut bytes = vec![1, 0, 0, 0, 5, 1, 1];
            bytes.extend_from_slice(&count.to_le_bytes());
            bytes.extend_from_slice(&[3, 0, 4, 0, 9, 0, 0, 1]);
            bytes.extend_from_slice(&[0; 8]);
            bytes.push(crate::reserved_ids::MadeIdle::FIRST.animation);
            bytes.extend_from_slice(&crate::reserved_ids::MadeIdle::FIRST.hold.to_le_bytes());
            bytes.push(killed);
            bytes.extend_from_slice(&[0; 4]);
            let mut r = Reader { bytes: &bytes, at: 0, checks: None, queued: None, far: None };
            read_patrols(&world, &mut r, VERSION)
        };
        assert!(now(1, 1).unwrap().points(5)[0].killed, "killed");
        assert_eq!(now(1, 2), Err(LoadError::Malformed), "neither killed nor not");
        assert!(now(2, 0).is_err(), "a point missing");
        let over = u16::try_from(crate::patrol::POINTS_MAX).unwrap() + 1;
        assert_eq!(now(over, 0), Err(LoadError::Malformed), "past the store");
        let mut wide = vec![1, 0, 0, 0, 5, 1, 0, 65];
        wide.resize(4096, 0);
        assert_eq!(read(&wide), Err(LoadError::Malformed), "more than an older save held");
        let led = |height: f32| {
            let point = crate::patrol::LostPoint { tile: (66, 511), height: height.to_bits() };
            let target = Target::Patrol {
                group: 5,
                point: 1,
                forward: true,
                lost: Some(point),
                unset: true,
            };
            let written = Goal { target, player: true, attempts: 0 };
            let mut out = [0u8; 23];
            super::goal(&mut Writer { out: &mut out, at: 0 }, &written);
            (
                read_goal(&mut Reader {
                    bytes: &out,
                    at: 0,
                    checks: None,
                    queued: None,
                    far: None,
                }),
                Ok(written),
            )
        };
        let (read, written) = led(0.625);
        assert_eq!(read, written, "a lost point's tile and height");
        assert_eq!(led(f32::NAN).0, Err(LoadError::Malformed), "no height");
        let patrolling = |point: u8| {
            let goal = goal(u32::from(point) | 1 << 8).unwrap();
            Unit { goal, alive: true, ..Unit::default() }
        };
        assert!(patrols_known(&patrolling(0), &[], (&groups, 8)), "a point of a live group");
        assert!(!patrols_known(&patrolling(1), &[], (&groups, 8)), "a point the group lacks");
        let lost = Some(crate::patrol::LostPoint { tile: (3, 4), height: 0 });
        let mut led = patrolling(0);
        led.goal.target = Target::Patrol { group: 5, point: 0, forward: true, lost, unset: false };
        assert!(patrols_known(&led, &[], (&empty, 8)), "the point its group lost");
        assert!(!patrols_known(&patrolling(0), &[], (&empty, 8)), "no point and none lost");
        let none = crate::patrol::Table::EMPTY;
        assert!(!patrols_known(&patrolling(0), &[], (&none, 8)), "a group that is not live");
        let body = Unit { alive: false, ..patrolling(0) };
        assert!(patrols_known(&body, &[], (&none, 8)), "a body's group was released");
    }

    /// Class fields civilization bonuses change (repair, aura reach, the time and cost cuts)
    /// survive a save.
    #[test]
    fn civilization_changes_are_saved() {
        let (mut first, mut second) = (Fixture::new(), Fixture::new());
        first.classes[1].repair_rate = 5.0;
        second.classes[1].repair_rate = 5.0;
        first.sets = vec![[0u64; crate::effects::SET_WORDS], [0b10; crate::effects::SET_WORDS]];
        let mut played = first.world(9);
        let mut category = crate::civilization::Category {
            unit_set: 1,
            ..crate::civilization::Category::default()
        };
        for (slot, value) in [(15, 0.1), (18, 0.2), (19, 0.3), (23, 0.15)] {
            category.values[slot - 1] = value;
        }
        let powers = [15, 18, 19, 23].map(|slot| crate::civilization::Power { category: 0, slot });
        played.apply_civilization(1, powers.into_iter(), &[category]);
        let mut bytes = vec![0u8; 1 << 20];
        let length = save(&played, &mut bytes).unwrap() as usize;
        let mut loaded = second.world(1);
        load(&mut loaded, &bytes[..length]).unwrap();
        assert_eq!(loaded.kind(1, 1), played.kind(1, 1), "the class as changed");
        assert!(played.kind(1, 1).reach.0 > 1.0, "a bonus was given");
    }

    /// A level of every upgrade stat, bought or from a scenario file's levels, survives a save.
    /// The Black Prince's person holds the transport room's, which saving once refused.
    #[test]
    fn a_level_of_every_upgrade_stat_is_saved() {
        let (mut first, mut second) = (Fixture::new(), Fixture::new());
        for fixture in [&mut first, &mut second] {
            fixture.classes[1].transport_capacity = 12;
        }
        let mut played = first.world(9);
        played.spawn(0, 1, 5.5, 6.5, None).unwrap();
        let base = played.rules.classes[1];
        for stat in (0..16u8).filter(|s| crate::upgrades::ported(*s)) {
            crate::upgrades::raise_stat(played.stats_mut(1, 1), &base, stat, 0.35);
        }
        assert_eq!(played.kind(1, 1).transport_capacity, 16, "four more places");
        let mut file = vec![0u8; 1 << 22];
        let length = crate::map::index(save(&played, &mut file).unwrap());
        let mut loaded = second.world(9);
        load(&mut loaded, &file[..length]).unwrap();
        assert_eq!(loaded.kind(1, 1), played.kind(1, 1), "every stat as raised");
        assert_eq!(loaded.kind(0, 1).transport_capacity, 12, "another player's copy");
        assert_eq!(loaded.checksum(), played.checksum());
    }

    /// The computer players' part of a save of `world`, which has no group and no computer
    /// player, put as the oldest version still read wrote it: a word for each of the thirty-two
    /// group slots a player had (until version 271), every center, request and held state in
    /// full, used or not (until version 273), the explorers asked for beside the explorers, a
    /// pool without them and eight pairs of walls (until version 272).
    /// Makes `older`, a save of a world whose civilizations have no name, one of `version`, before
    /// 284: without the players' records at its end.
    fn as_version(older: &mut vec::Vec<u8>, version: u32) {
        assert!(version < 284, "an older version");
        older.truncate(older.len() - PLAYER_COUNT_MAX * PLAYER_RECORD_BYTES_UNNAMED);
        older[4..8].copy_from_slice(&version.to_le_bytes());
    }

    /// `bytes`, a save of `world`, as the version before the fog images wrote it.
    pub(crate) fn without_fog_images(world: &World<'_>, bytes: &[u8]) -> vec::Vec<u8> {
        let mut out = vec![0u8; 1 << 22];
        let mut w = Writer { out: &mut out, at: 0 };
        fog_images(&mut w, world);
        let mut older = bytes[..bytes.len() - w.at].to_vec();
        older[4..8].copy_from_slice(&(FOG_VERSION - 1).to_le_bytes());
        assert!(older.len() < bytes.len(), "a count at least");
        older
    }

    fn older_players(bytes: &mut vec::Vec<u8>, world: &World<'_>) {
        use crate::computer::groups::{GROUPS_MAX, older::OLD_GROUPS};
        use crate::computer::older_explorers::{ASKED_MAX, OLD_PAIRS, OLD_POOL_WORDS};
        use crate::computer::walls::{PAIRS_AT, PAIRS_HEAD, WALL_WORDS};
        use crate::computer::{self, older, personnel::POOL_WORDS};
        let mut out = vec![0u8; 1 << 22];
        let mut w = Writer { out: &mut out, at: 0 };
        computer_players(&mut w, world);
        let length = w.at;
        let mut part = out[..length].to_vec();
        let at = bytes.windows(length).position(|bytes| bytes == part).expect("the part");
        let slots = PLAYER_COUNT_MAX;
        // From the last to the first, so that what lies before stays where it is.
        part.extend(vec![0; 4 * slots * (older::OLD_LOADED + 1 + 2 * ASKED_MAX)]);
        // Each player's empty set of units no group took (version 286), before the loaded
        // records' one word each.
        assert!(world.personnel.iter().all(|p| p.pending().is_empty()));
        let pending = length - 4 * slots * 2;
        part.drain(pending..pending + 4 * slots);
        let pools = pending - 4 * slots * POOL_WORDS;
        for slot in (0..slots).rev() {
            let start = pools + 4 * slot * POOL_WORDS;
            part.drain(start + 4 * OLD_POOL_WORDS..start + 4 * POOL_WORDS);
        }
        let after = crate::create_game::CONSTRUCTED_WORDS
            + computer::new_epoch::DRAWN_WORDS
            + computer::LENT_WORDS;
        let state_end = pools - 4 * after;
        part.splice(
            state_end..state_end,
            vec![0; 4 * slots * (older::OLD_COMPUTER + 2 * ASKED_MAX)],
        );
        let groups = slots * slots * computer::intelligence::FILE_WORDS;
        let centers = groups
            + slots * (GROUPS_MAX + computer::aid::words(&world.aid[0]).count())
            + slots * computer::research::RESEARCH_WORDS;
        assert!(world.centers.iter().all(|c| c.word_count() == 2), "no center");
        for slot in (0..slots).rev() {
            let pairs = centers + 2 * slots + slot * WALL_WORDS + PAIRS_AT;
            let gone = part.drain(4 * (pairs + 2 * OLD_PAIRS)..4 * (pairs + 2 * PAIRS_HEAD));
            assert!(gone.into_iter().all(|byte| byte == 0), "no pair");
        }
        for slot in (0..slots).rev() {
            let end = 4 * (centers + 2 * slot + 2);
            part.splice(end..end, vec![0; 4 * older::OLD_CENTERS * (2 + older::OLD_SITES)]);
        }
        let fewer = 4 * slots * (GROUPS_MAX - OLD_GROUPS);
        let groups = part.drain(4 * groups..4 * groups + fewer);
        assert!(groups.into_iter().all(|byte| byte == 0), "no group");
        bytes.splice(at..at + length, part);
    }

    /// The computer players' part of a save of `world`, which has no group, with a word for each
    /// of the sixty group slots a player had in versions 271 to 281.
    /// The personnel's set of units no group took (`Pool::pending`, version 286) survives a
    /// save: two ids pended out of order on player 1 load back ascending, and player 2's stays
    /// empty.
    #[test]
    fn the_units_no_group_took_are_saved() {
        let mut first = Fixture::sized(32);
        let played = first.world(9);
        played.personnel[1].pend(77);
        played.personnel[1].pend(5);
        played.personnel[1].pend(77);
        let mut bytes = vec![0u8; 1 << 22];
        let length = save(&played, &mut bytes).unwrap() as usize;
        let mut second = Fixture::sized(32);
        let mut loaded = second.world(1);
        load(&mut loaded, &bytes[..length]).unwrap();
        assert_eq!(loaded.personnel[1].pending(), [5, 77]);
        assert!(loaded.personnel[2].pending().is_empty());
    }

    /// Drops each player's empty set of units no group took (version 286) from a save of
    /// `world`, as a save before that version lacks it: the count before the loaded records'
    /// one word each, at the computer players' part's end.
    fn without_pending(bytes: &mut vec::Vec<u8>, world: &World<'_>) {
        assert!(world.personnel.iter().all(|p| p.pending().is_empty()));
        let mut out = vec![0u8; 1 << 22];
        let mut w = Writer { out: &mut out, at: 0 };
        computer_players(&mut w, world);
        let length = w.at;
        let slots = PLAYER_COUNT_MAX;
        let part = &out[..length];
        let at = bytes.windows(length).position(|bytes| bytes == part).expect("the part");
        let pending = at + length - 4 * slots * 2;
        assert!(bytes.drain(pending..pending + 4 * slots).all(|byte| byte == 0), "empty sets");
    }

    fn fewer_groups(bytes: &mut vec::Vec<u8>, world: &World<'_>) {
        use crate::computer::groups::{GROUPS_MAX, older::LIMITED_GROUPS};
        let mut out = vec![0u8; 1 << 22];
        let mut w = Writer { out: &mut out, at: 0 };
        computer_players(&mut w, world);
        let (length, slots) = (w.at, PLAYER_COUNT_MAX);
        // Up to the sets of units no group took, which [`without_pending`] may have dropped.
        let part = &out[..length - 4 * slots * 2];
        let at = bytes.windows(part.len()).position(|bytes| bytes == part).expect("the part");
        let groups = at + 4 * slots * slots * crate::computer::intelligence::FILE_WORDS;
        let fewer = 4 * slots * (GROUPS_MAX - LIMITED_GROUPS);
        assert!(bytes.drain(groups..groups + fewer).all(|byte| byte == 0), "no group");
    }

    /// A path longer than its unit's own waypoints survives a save whole. A save of version 266,
    /// which had no such section, still loads: a unit whose sixteen waypoints are all used
    /// plans again at their end, as it did then.
    #[test]
    fn long_paths_are_saved_and_older_saves_load() {
        let mut first = Fixture::sized(32);
        let mut played = first.world(9);
        let id = played.spawn(1, 1, 20.5, 20.5, None).unwrap();
        let index = played.index_of(id).unwrap();
        let path: vec::Vec<(u16, u16)> = (21..=40).map(|x| (x, 30)).collect();
        played.lay_path(index, &path, &[0.0; 20]);
        let mut bytes = vec![0u8; 1 << 22];
        let length = save(&played, &mut bytes).unwrap() as usize;
        let mut second = Fixture::sized(32);
        let mut loaded = second.world(1);
        load(&mut loaded, &bytes[..length]).unwrap();
        crate::digest::assert_loaded(&loaded, &mut played);
        let unit = *loaded.unit(id).unwrap();
        assert_eq!((unit.waypoints_left(), loaded.last_tile(&unit)), (20, Some((40, 30))));
        // The same game as version 266 wrote it: sixteen waypoints and neither that section nor
        // the ones after it (the fliers' points, the awaited, the area effects' sources, the
        // contacts' heights, the older marks, the standing points, the contacts' points, the
        // copies), each an empty count here.
        played.lay_path(index, &path[..16], &[0.0; 16]);
        let length = save(&played, &mut bytes).unwrap() as usize;
        let mut tail = vec![0u8; 1 << 22];
        let mut w = Writer { out: &mut tail, at: 0 };
        last_sections(&mut w, &played);
        let at = length - w.at - 36 - KEEPERS;
        assert_eq!(bytes[at..at + 36], [0; 36], "none of the nine sections");
        let mut older = without_fog_images(&played, &bytes[..length]);
        older.drain(at..at + 36 + KEEPERS);
        older_players(&mut older, &played);
        as_version(&mut older, 266);
        let mut third = Fixture::sized(32);
        let mut loaded = third.world(1);
        load(&mut loaded, &older).unwrap();
        let unit = *loaded.unit(id).unwrap();
        assert!(unit.path_cut && unit.waypoints_left() == 16, "to plan again at its end");
        older[4..8].copy_from_slice(&264u32.to_le_bytes());
        assert_eq!(load(&mut loaded, &older), Err(LoadError::NotASave), "older still");
    }

    /// A save of version 275 ends without the area effects' sources: it loads, and the effect a
    /// unit has listed is taken for its class's as it stands (`World::area_source`), here the
    /// same the world held.
    #[test]
    fn a_save_of_version_275_loads() {
        let mut first = Fixture::sized(32);
        let mut played = first.world(9);
        played.spawn(1, 1, 20.5, 20.5, None).unwrap();
        let mut bytes = vec![0u8; 1 << 22];
        let length = save(&played, &mut bytes).unwrap() as usize;
        let mut tail = vec![0u8; 1 << 22];
        let mut w = Writer { out: &mut tail, at: 0 };
        last_sections(&mut w, &played);
        // Version 278 added the heights of the contact points after the sources, version 280 the
        // older marks after those, version 283 the standing points after them and version 285
        // the contacts' points and the copies last (284 the players' records, at the end).
        let at = length - w.at - 24 - KEEPERS;
        assert_eq!(bytes[at..at + 24], [0; 24], "no source, height, older mark, point or copy");
        let versions = [
            (275u32, 24),
            (276, 20),
            (277, 20),
            (278, 16),
            (282, 12),
            (283, 8),
            (284, 8),
            (285, 0),
        ];
        for (version, dropped) in versions {
            let mut older = without_fog_images(&played, &bytes[..length]);
            older.drain(at + 24 - dropped..at + 24 + KEEPERS);
            without_pending(&mut older, &played);
            if version < 282 {
                fewer_groups(&mut older, &played);
            }
            if version < 284 {
                as_version(&mut older, version);
            } else {
                older[4..8].copy_from_slice(&version.to_le_bytes());
            }
            let mut second = Fixture::sized(32);
            let mut loaded = second.world(1);
            load(&mut loaded, &older).unwrap();
            crate::digest::assert_loaded(&loaded, &mut played);
        }
    }

    /// A save of version 280 has sixty group slots a player: it loads, and the slots past them
    /// are free.
    #[test]
    fn a_save_of_version_280_loads() {
        let mut first = Fixture::sized(32);
        let mut played = first.world(9);
        played.spawn(1, 1, 20.5, 20.5, None).unwrap();
        let mut bytes = vec![0u8; 1 << 22];
        let length = save(&played, &mut bytes).unwrap() as usize;
        let mut tail = vec![0u8; 1 << 22];
        let mut w = Writer { out: &mut tail, at: 0 };
        last_sections(&mut w, &played);
        // Nor has it the standing points (version 283), the contacts' points or the copies
        // (285), empty counts here.
        let at = length - w.at - 12 - KEEPERS;
        assert_eq!(bytes[at..at + 12], [0; 12], "no standing point, contact's point or copy");
        let mut older = without_fog_images(&played, &bytes[..length]);
        older.drain(at..at + 12 + KEEPERS);
        without_pending(&mut older, &played);
        fewer_groups(&mut older, &played);
        assert!(older.len() < length - 12 - KEEPERS, "a word for each slot it lacked");
        as_version(&mut older, 280);
        let mut second = Fixture::sized(32);
        let mut loaded = second.world(1);
        load(&mut loaded, &older).unwrap();
        crate::digest::assert_loaded(&loaded, &mut played);
    }

    /// The three sections before the last ones, each from a version of its own (299 to 301), all
    /// with something in them: this version gives back every one, and a save of each version
    /// before gives back those it had, with nothing for the rest.
    #[test]
    fn the_sections_of_versions_299_to_301_are_read_by_their_versions() {
        let mut first = Fixture::sized(32);
        let mut played = first.world(9);
        for at in [20.5, 24.5] {
            played.spawn(1, 1, at, at, None).unwrap();
        }
        let mut words = [0u32; crate::farm_ground::WORDS];
        (words[0], words[1], words[2]) = (played.units()[1].id, 1, 0.5f32.to_bits());
        played.unit_mut(0).builders_kept = -2;
        played.unit_mut(1).awaited_dead = (3, 5);
        assert!(played.farm_grounds.restore(&words), "a Farm's ground");
        let mut bytes = vec![0u8; 1 << 22];
        let length = save(&played, &mut bytes).unwrap() as usize;
        let mut tail = vec![0u8; 1 << 22];
        let mut w = Writer { out: &mut tail, at: 0 };
        last_sections(&mut w, &played);
        let end = length - w.at;
        // No airplane is queued (version 305): an empty count. The fog images are version 306's.
        let (dead, ground, builders) = (4 + 4 + 8, 4 + 4 * crate::farm_ground::WORDS, 4 + 8);
        let older = [(300, dead), (299, dead + ground), (298, dead + ground + builders)];
        for (version, lacking) in [(VERSION, 0), (305, 0), (301, 4)].into_iter().chain(older) {
            let mut older = if version == VERSION {
                bytes[..length].to_vec()
            } else {
                without_fog_images(&played, &bytes[..length])
            };
            older.drain(end - lacking..end);
            older[4..8].copy_from_slice(&u32::to_le_bytes(version));
            let mut second = Fixture::sized(32);
            let mut loaded = second.world(1);
            load(&mut loaded, &older).unwrap();
            let kept = loaded.units()[0].builders_kept;
            assert_eq!(kept, if version >= 299 { -2 } else { 0 }, "version {version}");
            let grounds = loaded.farm_grounds.all().len();
            assert_eq!(grounds, usize::from(version >= 300), "version {version}");
            let awaited = loaded.units()[1].awaited_dead;
            assert_eq!(awaited, if version >= 301 { (3, 5) } else { (0, 0) }, "version {version}");
            if version >= 301 {
                assert_eq!(loaded.farm_grounds, played.farm_grounds, "the very ground");
            }
        }
    }

    /// The airplanes queued at the airports come back in their order, one in two airports' queues
    /// too. A save of before version 305 keeps on each airplane its one queue and the stamp it
    /// joined with: its airplanes are queued at their own airports by their stamps, whatever
    /// their slots.
    #[test]
    fn the_airports_queues_are_read_by_their_versions() {
        use crate::air_queues::Place;
        let mut first = Fixture::sized(32);
        let mut played = first.world(9);
        let ids = [20.5, 22.5, 24.5].map(|at| played.spawn(1, 1, at, at, None).unwrap());
        for (at, flight) in [(0, 0x5a5a_0001u32), (1, 0x5a5a_0002)] {
            let unit = played.unit_mut(at);
            (unit.flight_milliseconds, unit.airport) = (flight, Some(ids[2]));
        }
        let place = |airplane, queue| Place { airport: ids[2], airplane, queue };
        let other = Place { airport: 77, ..place(ids[0], 2) };
        for one in [place(ids[1], 1), place(ids[0], 1), other] {
            assert!(played.air_queues.push(one));
        }
        let mut bytes = vec![0u8; 1 << 22];
        let length = save(&played, &mut bytes).unwrap() as usize;
        let mut second = Fixture::sized(32);
        let mut loaded = second.world(1);
        load(&mut loaded, &bytes[..length]).unwrap();
        assert_eq!(loaded.air_queues, played.air_queues, "every place");
        crate::digest::assert_loaded(&loaded, &mut played);
        let mut tail = vec![0u8; 1 << 22];
        let mut w = Writer { out: &mut tail, at: 0 };
        last_sections(&mut w, &played);
        let end = length - w.at;
        let mut older = without_fog_images(&played, &bytes[..length]);
        older.drain(end - 4 - 3 * 12..end);
        older[4..8].copy_from_slice(&304u32.to_le_bytes());
        // Past the flight time, the rounds, the airport and the clearance: queue and stamp.
        for (flight, queue, stamp) in [(0x5a5a_0001u32, 2u8, 9u32), (0x5a5a_0002, 1, 4)] {
            let found = older.windows(4).position(|w| w == flight.to_le_bytes()).unwrap() + 13;
            older[found] = queue;
            older[found + 1..found + 5].copy_from_slice(&stamp.to_le_bytes());
        }
        load(&mut loaded, &older).unwrap();
        assert_eq!(loaded.air_queues.all(), [place(ids[1], 1), place(ids[0], 2)], "by stamp");
    }

    /// Whether an auto waypoint lets its unit fight is bit 1 of its point's byte from version 292
    /// on: both loads give back the world saved. A save of version 291 has the bit clear in every
    /// byte, whatever its order: it loads, the waypoint still leads, and the order still counts
    /// as a move that may fight.
    #[test]
    fn a_waypoint_keeps_whether_it_engages_and_a_save_of_version_291_loads() {
        use crate::behavior::{Facing, Goal, Point, Target};
        for (version, engages) in [(VERSION, true), (VERSION, false), (291, false)] {
            let mut first = Fixture::sized(32);
            let mut played = first.world(9);
            played.spawn(1, 1, 20.5, 20.5, None).unwrap();
            let mut target = Target::location(40, 40);
            if let Target::Location { facing, .. } = &mut target {
                *facing = Facing::NONE.with_engage(true);
            }
            let unit = played.unit_mut(0);
            unit.goal = Goal { target, player: false, attempts: 0 };
            crate::routes::put_behind_waypoint(unit, (30, 30));
            assert!(unit.chain.engages(0), "made from a move that may fight");
            unit.chain.put(0, (30, 30), Point::Centre, engages);
            unit.goal.target = unit.chain.target(0);
            let mut bytes = vec![0u8; 1 << 22];
            let length = save(&played, &mut bytes).unwrap() as usize;
            let mut older = bytes[..length].to_vec();
            if version < 293 {
                older = without_fog_images(&played, &older);
                let mut tail = vec![0u8; 1 << 22];
                let mut w = Writer { out: &mut tail, at: 0 };
                last_sections(&mut w, &played);
                let at = length - w.at - 20;
                let none = older.drain(at..at + 20);
                assert_eq!(none.as_slice(), [0; 20], "no farm, builder, dead or airplane kept");
            }
            older[4..8].copy_from_slice(&version.to_le_bytes());
            let mut second = Fixture::sized(32);
            let mut loaded = second.world(1);
            load(&mut loaded, &older).unwrap();
            let unit = loaded.units()[0];
            assert_eq!(unit.chain.engages(0), engages, "version {version}");
            assert_eq!(unit.chain.head(&unit.goal), Some((30, 30)), "the waypoint leads");
            assert!(loaded.attack_move_pending(&unit), "the order may fight");
            crate::digest::assert_loaded(&loaded, &mut played);
        }
    }

    /// A walk of 200 waypoints, most of them put away (version 318), comes back whole: the same
    /// waypoints in the same order, points and all, and the same world after. So does one of
    /// 8,000, near the most a unit has room for.
    #[test]
    fn a_long_walk_is_saved_with_its_far_waypoints() {
        [200, 8_000].into_iter().for_each(long_walk_survives);
    }

    fn long_walk_survives(waypoints: u16) {
        use crate::behavior::{Goal, Point, Target};
        let mut first = Fixture::sized(32);
        let mut played = first.world(9);
        played.spawn(1, 1, 20.5, 20.5, None).unwrap();
        let order = Goal { target: Target::location(40, 40), player: true, attempts: 0 };
        let routed = Some(crate::routes::route_key(&order.target));
        let mut chain = crate::routes::Chain::default();
        (chain.routed, chain.order) = (routed, order);
        for n in 0..waypoints {
            let point = if n % 3 == 0 { Point::exact(9.25, 2.5, 1.0) } else { Point::Centre };
            played.waypoint_push(&mut chain, ((n % 60, 4 + n % 59), point, n % 5 == 0));
        }
        let head = Goal { target: played.waypoint_target(&chain, 0), player: true, attempts: 0 };
        let unit = played.unit_mut(0);
        (unit.chain, unit.goal) = (chain, head);
        assert!(!chain.far.is_empty(), "some are put away");
        let mut bytes = vec![0u8; 1 << 22];
        let length = save(&played, &mut bytes).unwrap() as usize;
        let mut second = Fixture::sized(32);
        let mut loaded = second.world(1);
        load(&mut loaded, &bytes[..length]).unwrap();
        let walk = |world: &World<'_>| {
            let chain = world.units()[0].chain;
            (0..chain.waypoints())
                .map(|n| world.waypoint_target(&chain, n))
                .collect::<vec::Vec<_>>()
        };
        assert_eq!(
            (walk(&loaded).len(), walk(&loaded)),
            (usize::from(waypoints), walk(&played)),
            "every one"
        );
        assert_eq!(loaded.checksum(), played.checksum(), "far ones hashed too");
        crate::digest::assert_loaded(&loaded, &mut played);
    }

    /// A save of version 279 ends without the marks past a unit's own: it loads, and the unit
    /// keeps its eight newest, as that version did.
    #[test]
    fn a_save_of_version_279_loads() {
        let mut first = Fixture::sized(32);
        let mut played = first.world(9);
        played.spawn(1, 1, 20.5, 20.5, None).unwrap();
        for id in 101..=108 {
            played.mark_for_test(0, id);
        }
        let mut bytes = vec![0u8; 1 << 22];
        let length = save(&played, &mut bytes).unwrap() as usize;
        let mut tail = vec![0u8; 1 << 22];
        let mut w = Writer { out: &mut tail, at: 0 };
        last_sections(&mut w, &played);
        let at = length - w.at - 16 - KEEPERS;
        assert_eq!(bytes[at..at + 16], [0; 16], "no older mark, point or copy");
        let mut older = without_fog_images(&played, &bytes[..length]);
        older.drain(at..at + 16 + KEEPERS);
        without_pending(&mut older, &played);
        fewer_groups(&mut older, &played);
        as_version(&mut older, 279);
        let mut second = Fixture::sized(32);
        let mut loaded = second.world(1);
        load(&mut loaded, &older).unwrap();
        assert!(loaded.units()[0].unreachable.full(), "its own eight");
        crate::digest::assert_loaded(&loaded, &mut played);
    }

    /// A calamity's afflicted units: their count is a byte before version 280 and two since, as
    /// a crowd's plague (`ContagionAddInfected_004aea34`, a vector) holds more than 255.
    #[test]
    fn a_calamitys_crowd_is_saved_and_an_older_count_read() {
        let older = [2u8, 7, 0, 0, 0, 9, 0, 0, 0];
        let mut r = Reader { bytes: &older, at: 0, checks: None, queued: None, far: None };
        let (infected, count) = read_afflicted(&mut r, 279).unwrap();
        assert_eq!((&infected[..2], count, r.at), (&[7, 9][..], 2, 9));
        let with_plague = || {
            let mut fixture = Fixture::sized(32);
            let kind = crate::calamity::KIND_PLAGUE;
            fixture.calamities = vec![crate::calamity::Class { kind, ..Default::default() }];
            fixture
        };
        let (mut first, mut second) = (with_plague(), with_plague());
        let mut played = first.world(9);
        for _ in 0..40 {
            let mut plague =
                crate::calamity::Calamity { infected_count: 300, ..Default::default() };
            (0u32..300).for_each(|at| plague.infected[crate::map::index(at)] = 1000 + at);
            played.append_calamity(plague);
        }
        let mut bytes = vec![0u8; 1 << 22];
        let length = save(&played, &mut bytes).unwrap() as usize;
        let mut loaded = second.world(1);
        load(&mut loaded, &bytes[..length]).unwrap();
        assert_eq!(loaded.calamities(), played.calamities(), "forty, with all their units");
    }

    /// A Time Warp's `+0x60` is the yaw its unit was lifted with (004ace89), which may be
    /// negative: this format keeps it, and so does the original's record. An earthquake's is a
    /// delay, refused below 0.
    #[test]
    fn a_time_warp_keeps_the_yaw_it_lifted_with() {
        use crate::calamity::{Calamity, KIND_EARTHQUAKE, KIND_TIME_WARP};
        let with = |kind| {
            let mut fixture = Fixture::new();
            fixture.calamities = vec![crate::calamity::Class { kind, ..Default::default() }];
            fixture
        };
        let mut warp = Calamity {
            caster: u32::MAX,
            infected_count: 1,
            cracked: true,
            delay: -2.25,
            height: 1.5,
            ..Calamity::default()
        };
        for (kind, taken) in [(KIND_TIME_WARP, true), (KIND_EARTHQUAKE, false)] {
            let (mut first, mut second) = (with(kind), with(kind));
            let mut played = first.world(9);
            warp.infected[0] = played.spawn(1, 2, 5.5, 6.5, None).unwrap();
            played.append_calamity(warp);
            let mut bytes = vec![0u8; 1 << 22];
            let length = save(&played, &mut bytes).unwrap() as usize;
            let mut loaded = second.world(1);
            assert_eq!(load(&mut loaded, &bytes[..length]).is_ok(), taken, "kind {kind}");
            if taken {
                assert_eq!(loaded.calamities(), played.calamities());
                let written = played.save_calamities(&mut bytes).unwrap() as usize;
                let mut third = with(kind);
                let mut restored = third.world(1);
                let same = restored.spawn(1, 2, 5.5, 6.5, None);
                assert_eq!(same, Ok(warp.infected[0]), "its unit is there");
                restored.restore_calamities(&bytes[..written], (0, 0xe7)).unwrap();
                let read = restored.calamities().last().unwrap();
                assert_eq!((read.delay, read.height), (-2.25, 1.5), "the original's record");
            }
        }
    }

    /// Eight players' towns hold more patrol points than a byte counts, and every one is a unit
    /// of the original's checksum (`CreatePoint_00552947`): three hundred are kept, counted and
    /// saved, with the term each gives.
    #[test]
    fn more_town_points_than_a_byte_counts_are_kept_and_saved() {
        let with_points = || {
            let mut fixture = Fixture::sized(32);
            let point = usize::from(crate::start::PATH_POINT);
            fixture.classes.resize(point + 1, Class::default());
            (fixture.classes[point].present, fixture.classes[point].hit_points) = (true, 1);
            fixture
        };
        let mut first = with_points();
        let mut played = first.world(9);
        let mut term = 0u32;
        for at in 0..300i32 {
            let tile = (at % 20, at / 20);
            played.make_town_point(1, tile);
            term = term.wrapping_add(crate::parity::unit_term(1, tile));
        }
        assert_eq!((played.town_points().len(), played.town_points_term()), (300, term));
        let mut bytes = vec![0u8; 1 << 22];
        let length = save(&played, &mut bytes).unwrap() as usize;
        let mut second = with_points();
        let mut loaded = second.world(1);
        load(&mut loaded, &bytes[..length]).unwrap();
        crate::digest::assert_loaded(&loaded, &mut played);
        assert_eq!((loaded.town_points().len(), loaded.town_points_term()), (300, term));
    }

    /// A patrol a player ordered keeps the idle and the hold each point drew as it was made
    /// (`CreatePoint_00552947`), so that a town that takes the patrol over (`FUN_004a6cb4`) has
    /// them in its table and the game can still be saved: straight on, and after a save and load
    /// between the order and the town. A save of version 344 has no idles, and its points get the
    /// first. One that is no idle is refused.
    #[test]
    fn a_patrol_s_points_keep_their_idles_for_the_town_that_takes_it() {
        let land = || {
            let mut fixture = Fixture::sized(32);
            let point = usize::from(crate::start::PATH_POINT);
            fixture.classes.resize(point + 1, Class::default());
            let class = &mut fixture.classes[point];
            (class.present, class.hit_points) = (true, 1);
            for which in [crate::animation::IDLE, crate::animation::IDLE_ALTERNATE] {
                class.animations[usize::from(which)].loop_delay_milliseconds = 5000;
            }
            fixture.classes[4].unit_class = 2;
            fixture
        };
        let mut seen = [false; 2];
        for seed in 1..9 {
            let mut first = land();
            let mut played = first.world(seed);
            played.start_towns();
            let building = played.spawn(1, 4, 29.5, 29.5, None).unwrap();
            let index = played.index_of(building).unwrap();
            played.town_gained(index);
            let on = &played.units()[index as usize];
            let corner = crate::original::tile_of(&played, on, true);
            let corner = (u16::try_from(corner.0).unwrap(), u16::try_from(corner.1).unwrap());
            let slot = played.new_patrol_group(1).unwrap();
            for tile in [(50, 50), corner, (52, 40)] {
                assert!(played.put_patrol_point((1, slot), tile, None), "laid");
            }
            let laid = played.patrols.points(slot).to_vec();
            let idle = laid[1].idle;
            assert!((1..=5000).contains(&idle.hold), "part way through its hold");
            seen[usize::from(idle.animation - 7)] = true;
            // A unit walks it, so that no group is released.
            let walker = played.spawn(1, 1, 36.5, 36.5, None).unwrap();
            let walker = played.index_of(walker).unwrap();
            let (forward, lost, unset) = (true, None, false);
            let target = Target::Patrol { group: slot, point: 1, forward, lost, unset };
            played.unit_mut(walker).goal = Goal { target, player: true, attempts: 0 };
            let mut bytes = vec![0u8; 1 << 22];
            let length = save(&played, &mut bytes).unwrap() as usize;
            let mut second = land();
            let mut loaded = second.world(1);
            load(&mut loaded, &bytes[..length]).unwrap();
            assert_eq!(loaded.patrols.points(slot), laid, "every point as it was made");
            for world in [&mut played, &mut loaded] {
                let next = world.spawn(1, 4, 33.5, 29.5, None).unwrap();
                world.town_gained(world.index_of(next).unwrap());
                let point = world.town_points().iter().find(|p| p.id == laid[1].id).unwrap();
                let kept = (point.animation, point.carried_milliseconds);
                assert_eq!(kept, (idle.animation, idle.hold), "the town's in the same idle");
                assert!(world.patrols[usize::from(slot)].town, "taken over");
                let mut after = vec![0u8; 1 << 22];
                let length = save(world, &mut after).unwrap() as usize;
                let mut third = land();
                let mut again = third.world(1);
                load(&mut again, &after[..length]).unwrap();
                assert!(again.town_points() == world.town_points(), "saved with the town");
            }
            // The same save as version 344 wrote its patrol, and with an animation that is no idle.
            let record = |now: bool| {
                let mut bytes = vec![slot, 1, 0, 3];
                bytes.extend_from_slice(&[0u8; 1][..usize::from(now)]);
                for point in &laid {
                    bytes.extend_from_slice(&point.tile.0.to_le_bytes());
                    bytes.extend_from_slice(&point.tile.1.to_le_bytes());
                    for word in [point.id, point.height, point.listed] {
                        bytes.extend_from_slice(&word.to_le_bytes());
                    }
                    if now {
                        bytes.push(point.idle.animation);
                        bytes.extend_from_slice(&point.idle.hold.to_le_bytes());
                        bytes.push(0);
                    }
                }
                // The killed points, a bit each.
                bytes.extend_from_slice(&[0u8; 8][..if now { 0 } else { 8 }]);
                bytes
            };
            let written = record(true);
            let mut found = (0..length).filter(|at| bytes[*at..].starts_with(&written));
            let place = found.next().expect("the patrol's record");
            assert!(found.next().is_none(), "one record");
            let mut older = bytes[..length].to_vec();
            older.splice(place..place + written.len(), record(false));
            older[4..8].copy_from_slice(&344u32.to_le_bytes());
            // And with the fewer places on the world's list it had then, 2,048, the others the last,
            // which lead the free places behind their count.
            let places = u32::try_from(crate::unit_list::PROJECTILE_PLACES).unwrap();
            let fewer = crate::unit_list::POINT_PLACES - crate::unit_list::OLDER_POINT_PLACES;
            let fewer = u32::try_from(fewer).unwrap();
            let last = [places - 1, places - 2, places - 3];
            let last = last.map(|place| u16::try_from(place).unwrap().to_le_bytes()).concat();
            let mut lists = (4..older.len()).filter(|at| older[*at..].starts_with(&last));
            let free = lists.next().expect("the free places");
            assert!(lists.next().is_none(), "one list of them");
            let count = u32::from_le_bytes(older[free - 4..free].try_into().unwrap());
            assert!(count <= places && count > fewer, "a count of places: {count}");
            older[free - 4..free].copy_from_slice(&(count - fewer).to_le_bytes());
            older.drain(free..free + 2 * crate::map::index(fewer));
            let mut fourth = land();
            let mut old = fourth.world(1);
            load(&mut old, &older).unwrap();
            let mut whole = land();
            let mut whole = whole.world(1);
            load(&mut whole, &bytes[..length]).unwrap();
            let free = [&old, &whole].map(|world| world.unit_list.free_places().to_vec());
            assert!(free[0] == free[1], "the new places free, below the others");
            let read = old.patrols.points(slot);
            let first = crate::reserved_ids::MadeIdle::FIRST;
            let expected = laid.iter().map(|point| crate::patrol::Point { idle: first, ..*point });
            assert!(read.iter().copied().eq(expected), "the same patrol, each in the first idle");
            // The second point's idle: past the header, one point's 22 bytes and 16 of its own.
            bytes[place + 5 + 22 + 16] = 0;
            let mut fifth = land();
            let refused = load(&mut fifth.world(1), &bytes[..length]);
            assert!(refused.is_err(), "an attack is no idle");
        }
        assert_eq!(seen, [true; 2], "both idles drawn");
    }

    /// The saves main's own builds wrote before the computer players' changes still load: version
    /// 268 without the fliers' points, versions 269 and 270 with them (the same here, with no
    /// projectile in flight), all three with the older groups, explorers, requests and centers
    /// and nobody awaited. With its points a flier goes on as it was; without, by its tiles.
    #[test]
    fn saves_of_versions_268_to_270_load() {
        let mut first = Fixture::sized(32);
        let mut played = first.world(9);
        let id = played.spawn(1, 1, 20.5, 20.5, None).unwrap();
        let index = played.index_of(id).unwrap();
        played.lay_path(index, &[(22, 21), (24, 22), (26, 23)], &[0.0; 3]);
        let points = [(22.25, 21.5), (24.5, 22.75), (26.125, 23.5)];
        let flier = played.unit_mut(index);
        flier.exact = true;
        flier.waypoint_points[..3].copy_from_slice(&points);
        let mut bytes = vec![0u8; 1 << 22];
        let length = save(&played, &mut bytes).unwrap() as usize;
        let mut tail = vec![0u8; 1 << 22];
        let mut w = Writer { out: &mut tail, at: 0 };
        last_sections(&mut w, &played);
        // The long paths' count, the flights (a count, then an id, a byte and three points), and
        // the counts of those awaited, of the area effects' sources, of the contacts' heights and
        // of the older marks, the standing points, the contacts' points and the copies.
        let flights = 4 + 4 + 1 + 3 * 8;
        let at = length - w.at - (4 + flights + 28) - KEEPERS;
        assert_eq!(bytes[at + 4..at + 8], 1u32.to_le_bytes(), "one flight");
        assert_eq!(bytes[at + 4 + flights..at + 32 + flights], [0; 28], "none of the seven");
        for version in [268u32, 269, 270] {
            let dropped = if version < 269 { at + 4 } else { at + 4 + flights };
            let mut older = without_fog_images(&played, &bytes[..length]);
            older.drain(dropped..at + 32 + flights + KEEPERS);
            older_players(&mut older, &played);
            as_version(&mut older, version);
            let mut second = Fixture::sized(32);
            let mut loaded = second.world(1);
            load(&mut loaded, &older).unwrap_or_else(|error| panic!("{version}: {error:?}"));
            let unit = *loaded.unit(id).unwrap();
            assert_eq!((unit.waypoints_left(), unit.exact), (3, version >= 269), "{version}");
            if version >= 269 {
                assert_eq!(unit.waypoint_points[..3], points, "its own points");
                crate::digest::assert_loaded(&loaded, &mut played);
            }
        }
    }

    /// What triggers mark on players and units (whole-map sight, civilization points, the
    /// scenario variables, a unit's marks) and what players have selected survive a save, and a sight bit past the slots
    /// is refused.
    #[test]
    fn trigger_marks_are_saved() {
        let (mut first, mut second) = (Fixture::new(), Fixture::new());
        let mut played = first.world(9);
        let id = played.spawn(1, 1, 5.5, 5.5, None).unwrap();
        let index = played.index_of(id).unwrap();
        played.change_attribute(index, 19, (2, 7), false);
        played.set_sees_all(1, true);
        played.set_sight(2, false);
        played.add_civilization_points(1, 40);
        played.change_variable(1, 9, true, -3);
        played.order_select(2, id, true);
        let mut bytes = vec![0u8; 1 << 20];
        let length = save(&played, &mut bytes).unwrap() as usize;
        let mut loaded = second.world(1);
        load(&mut loaded, &bytes[..length]).unwrap();
        crate::digest::assert_loaded(&loaded, &mut played);
        assert_eq!(loaded.unit(id).unwrap().marks, [0, 0, 7], "the mark as set");
        assert_eq!((loaded.viewed_unit(2), loaded.viewed_unit(1)), (Some(id), None), "its look");
        assert!(loaded.sees_all(1) && !loaded.sees_all(2));
        assert!(loaded.sight_on(1) && !loaded.sight_on(2), "sight off, saved");
        assert_eq!(loaded.civilization_points(1), 40);
        assert_eq!((loaded.variable(1, 9), loaded.variable(1, 0)), (-3, 0), "the variable set");
        // The sight mask is the word after the population targets, before the points, the
        // variables, the sun's five bytes, the handicap's five bytes, the empty chat line's byte, the herds' eight
        // (none, versions 88 and 89), the environment's seven words (version 113) and the
        // players in use's byte (version 128), the file's computer kinds (130) and the replaced
        // seats (219).
        let variables = 4 * crate::world::VARIABLE_COUNT * PLAYER_COUNT_MAX + 5;
        let at = length
            - FORMATION_BYTES
            - ai_tail_bytes()
            - 4
            - 4
            - 1
            - 28
            - 8
            - 1
            - 5
            - variables
            - 4 * PLAYER_COUNT_MAX
            - 4;
        bytes[at + 3] = 0x80;
        let mut refused = Fixture::new();
        let mut refused = refused.world(1);
        assert_eq!(load(&mut refused, &bytes[..length]), Err(LoadError::Malformed));
    }

    /// The bytes an untouched world's AI variables and scenario orders (version 132) and its
    /// combat managers' task lists (version 134) take at the save's end, after the players in
    /// use, with the count of the fog images (version 306), none.
    pub(crate) fn ai_tail_bytes() -> usize {
        let mut words = 0usize;
        crate::computer::variables::Variables::EMPTY.visit(&mut |_| words += 1);
        crate::computer::scenario_ai::Orders::EMPTY.visit(&mut |_| words += 1);
        // Each player's count of tasks, the world's place taken by the rectangles' serial.
        words += PLAYER_COUNT_MAX;
        crate::computer::wonder_response::Watch::EMPTY.visit(&mut |_| words += 1);
        crate::computer::respond::Hits::EMPTY.visit(&mut |_| words += 1);
        4 * words + 4
    }

    /// The world's game flags and town counter (`crate::world_options`, version 141) come back
    /// from a save as they were set.
    #[test]
    fn the_world_options_are_saved() {
        let (mut first, mut second) = (Fixture::new(), Fixture::new());
        let mut played = first.world(9);
        let options = crate::world_options::WorldOptions {
            unit_improvements: 0,
            teams_locked: 1,
            cheats_allowed: 0,
            town_counter: 1234,
        };
        assert_eq!(played.options(), crate::world_options::WorldOptions::START);
        played.set_options(options);
        played.set_scenario_game(true);
        let mut bytes = vec![0u8; 1 << 20];
        let length = save(&played, &mut bytes).unwrap() as usize;
        let mut loaded = second.world(1);
        load(&mut loaded, &bytes[..length]).unwrap();
        assert_eq!(loaded.options(), options, "as set");
        assert!(loaded.scenario_game(), "a scenario's game still");
        crate::digest::assert_loaded(&loaded, &mut played);
    }

    /// The combat handicap's level is saved and checksummed; a level above 2, or a word after
    /// it that is not 0, is refused.
    #[test]
    fn the_handicap_is_saved() {
        let (mut first, mut second) = (Fixture::new(), Fixture::new());
        let mut played = first.world(9);
        let before = played.checksum();
        played.set_handicap_level(0);
        assert_ne!(played.checksum(), before, "checksummed");
        let mut bytes = vec![0u8; 1 << 20];
        let length = save(&played, &mut bytes).unwrap() as usize;
        let mut loaded = second.world(1);
        load(&mut loaded, &bytes[..length]).unwrap();
        crate::digest::assert_loaded(&loaded, &mut played);
        assert_eq!(loaded.handicap_level(), 0, "easy still");
        // The level and the word after it, before the empty chat line's byte, the herds' eight bytes and the environment's
        // seven words, the players in use's byte, the computer kinds' word and the replaced seats'
        // word; the players in use
        // may not be none. The AI variables and scenario orders follow (`ai_tail_bytes`), then
        // the formations.
        let end = length - FORMATION_BYTES - ai_tail_bytes();
        let ends = [(end - 37 - 14, 3u8), (end - 37 - 13, 1u8), (end - 9, 0u8)];
        for (at, value) in ends {
            let mut bad = bytes[..length].to_vec();
            bad[at] = value;
            let mut refused = Fixture::new();
            let mut refused = refused.world(1);
            assert_eq!(load(&mut refused, &bad), Err(LoadError::Malformed), "byte {at}");
        }
    }
}
