//! The out-of-sync dump (`WriteOutOfSyncDump_00545ebf` with its first argument 1,
//! `notes/parity.md` 3): what a peer writes to `OOS YYYY.MM.DD - HHh.MMm.SSs.log` when a
//! communications tick asks for it, so the files of two peers can be laid side by side.
//!
//! The lines are the original's, word for word and space for space, for what the port holds as
//! the original does:
//!
//! 1. Each player in use (`DAT_009183cc`) in index order, nature first: its number (`+0x45c`); its selection
//!    (`+0x9bc`, `crate::selection_orders`'s vector) with each member's index and id, in decimal
//!    and in hex; its active groups (`+0x838`, `crate::active_groups`), each with its members;
//!    then its two air traffic controls (`EEAirTrafficControl::DumpOOSInformation` 00542fdb),
//!    their room and their airplanes' size, and each airport with its queued requests.
//! 2. Every complex unit (slot 17, `EEComplexUnit::virtual_17` 005eb579): its id, owner, object,
//!    tile and hit points (the terms the checksum sums), its action, and whether it has a group;
//!    then the rest of its state (`crate::oos_dump_unit`).
//!    The towns' patrol points are among them, as in the original's own dumps
//!    (`game/parity/neoee*-oos-*.log`, `notes/parity.md` 9).
//! 3. The trailer: the physics ticks run (`+0xb4`) and the current one (`+0x80`, from the tick
//!    the file restored), the continent manager's checksum (`DAT_00917cd8`, which no code of the
//!    game writes, so 0), the overall checksum (the constant 0: the dump is written before the
//!    sum), the generator's state, the input messages executed, the messages waiting in the
//!    queue (`+0x14`) and the physics ticks the tick still grants (`+0xb8`, always 0 here: a
//!    communications tick is taken only when none is left).
//!
//! **[port]** Left out: the path manager's section (`EEPathManager::DumpOutOfSync_004a1065`:
//! its sub-sectors and queues), a unit's lines that `crate::oos_dump_unit` names, all but the
//! first of a town's patrol point, and the complex units the port keeps as no unit of its own: the
//! projectiles and the patrol orders' points, which the checksum counts; the units
//! come in the port's table order, not the original's list's, so a comparison goes by their
//! ids. Each line ends in `\n`, as written: the original's text mode makes `\r\n` of it on
//! Windows, which the caller does.

use crate::parity::OriginalCounters;
use crate::world::World;
use core::fmt::{Result, Write};

/// The room a dump needs besides its text ([`World::write_out_of_sync_dump`]).
pub const ROOM_BYTES: usize = crate::save_record::ROOM_BYTES;

/// The prefix of every line of the dump but the air traffic controls'.
pub(crate) const PREFIX: &str = "OUT OF SYNCH DUMP:";

/// The two air traffic controls of a player, by their class kind (`player+0x9c8 + 4 kind`,
/// `notes/actions.md` 11.1): the airports' and the carriers' **[likely: the dump's order]**.
const CONTROLS: [i32; 2] = [1, crate::airplane::CARRIER_TRAFFIC];

/// The action of a town's patrol point, Idle, which it never leaves: it is never activated
/// (`crate::start`). Every one of the original's dumps shows it.
const IDLE: u16 = 5000;

/// A word as the original's `%d` prints it: signed.
fn signed(value: u32) -> i32 {
    i32::from_ne_bytes(value.to_ne_bytes())
}

impl World<'_> {
    /// Writes the out-of-sync dump of this state to `out` (module docs). `room` is for one
    /// unit's lists at a time: [`ROOM_BYTES`] hold any unit's.
    pub fn write_out_of_sync_dump(
        &self,
        counters: OriginalCounters,
        room: &mut [u8],
        out: &mut dyn Write,
    ) -> Result {
        for player in 0..self.players_in_use() {
            self.dump_player(player, out)?;
        }
        let mut units = 0u32;
        for (index, unit) in (0u32..).zip(self.units()) {
            if let Some(tile) = self.original_listed_tile(unit) {
                let held = (unit.id, unit.owner, unit.class);
                let hit_points = i32::try_from(unit.signed_hit_points()).expect("an int's");
                let state = (hit_points, unit.action);
                dump_unit(held, tile, state, unit.group, out)?;
                self.dump_unit_state(index, room, out)?;
                units += 1;
            }
        }
        for point in self.town_points().iter().filter(|p| !p.waiting) {
            let tile = (i32::from(point.tile.0), i32::from(point.tile.1));
            // A file's have no id before the first tick's drain, which the original keeps as -1
            // (its dump of tick 0); the port gives them theirs as it loads.
            let unnumbered = point.id == 0 || self.tick() == 0 && self.scenario_game();
            let id = if unnumbered { u32::MAX } else { point.id };
            let held = (id, point.owner, crate::start::PATH_POINT);
            // One killed before it is activated is Dying for good.
            let action = if point.killed { crate::death::DYING } else { IDLE };
            let state = (i32::from(!point.killed), action);
            dump_unit(held, tile, state, crate::active_groups::NO_GROUP, out)?;
        }
        // Those killed in the flush that made them stay on the list, Dying with no hit points.
        for point in self.town_lists.dropped_points() {
            let tile = (i32::from(point.tile.0), i32::from(point.tile.1));
            let held = (point.id, point.owner, crate::start::PATH_POINT);
            dump_unit(held, tile, (0, crate::death::DYING), crate::active_groups::NO_GROUP, out)?;
        }
        // The projectiles' first lines; what each holds besides is left out **[port]**.
        self.projectiles_listed(&mut |held, tile, state| {
            dump_unit(held, tile, state, crate::active_groups::NO_GROUP, out)
        })?;
        self.dump_trailer(counters, out)?;
        assert!(units <= self.unit_count, "each unit once at most");
        assert!(self.player_count() >= 1, "nature at least");
        Ok(())
    }

    /// A player's section: its number, its selection, its active groups and its two air traffic
    /// controls.
    fn dump_player(&self, player: u8, out: &mut dyn Write) -> Result {
        let banner = "**************";
        writeln!(out)?;
        writeln!(out, "{PREFIX}  {banner}  Player Number: {player}  *************")?;
        let selected = self.moves.selected.of(usize::from(player));
        writeln!(out)?;
        writeln!(
            out,
            "{PREFIX}  {banner}  Selected Group Count: {}  *************",
            selected.len()
        )?;
        for (index, &id) in selected.iter().enumerate() {
            writeln!(out, "{PREFIX} Unit #{index} has an id of {}({id:08x})", signed(id))?;
        }
        let groups = self.moves.groups.slots.iter().enumerate();
        let groups = groups.filter(|(_, g)| g.count > 0 && g.player == player);
        let count = groups.clone().count();
        writeln!(out)?;
        writeln!(out, "{PREFIX}  {banner}  Active Group Count: {count}  *************")?;
        for (index, (slot, _)) in groups.enumerate() {
            let slot = u16::try_from(slot + 1).expect("a bounded table");
            let (members, count) = self.group_members(slot);
            writeln!(out)?;
            writeln!(out, "{PREFIX}  Active Group #{index} has a unit count of {count}")?;
            for (member, &at) in members[..count].iter().enumerate() {
                let id = self.units()[crate::map::index(at)].id;
                writeln!(out, "{PREFIX} Unit #{member} has an id of {}({id:08x})", signed(id))?;
            }
        }
        for kind in CONTROLS {
            self.dump_control(player, kind, out)?;
        }
        assert!(selected.len() <= crate::active_groups::MEMBERS_MAX, "a bounded selection");
        assert!(count <= crate::active_groups::GROUPS_MAX, "a bounded table");
        Ok(())
    }

    /// One air traffic control (`EEAirTrafficControl::DumpOOSInformation` 00542fdb): its room
    /// (`+0x18`) and its airplanes' size (`+0x1c`), then each airport in the control's order
    /// with its landing queue and its takeoff queue, front to back, each request with its
    /// airplane's id and its kind (1 to land, 0 to take off, as the checksum counts it).
    fn dump_control(&self, player: u8, kind: i32, out: &mut dyn Write) -> Result {
        use crate::behavior::airports::traffic::{LANDING, TAKEOFF};
        let control = "EEAirTrafficControl::DumpOOSInformation - The";
        let (room, used) = self.air_traffic_totals(player, kind);
        writeln!(out, "{control} max cargo weight is {room}")?;
        writeln!(out, "{control} used cargo weight is {used}")?;
        let mut last = None;
        let mut airports = 0u32;
        for _ in 0..self.unit_count {
            let Some(place) = self.airport_after(player, kind, last) else { break };
            let id = self.units()[crate::map::index(place.1)].id;
            writeln!(out, "{control} Airport {airports} ID is #{id:08x}")?;
            for (queue, label) in [(LANDING, "Landing"), (TAKEOFF, "Takeoff")] {
                let asked = u32::from(queue == LANDING);
                for (request, airplane) in self.air_queues.queue(id, queue).enumerate() {
                    write!(out, "{control} {label} Request {request} has a unit ID of ")?;
                    writeln!(out, "#{airplane:08x} with a request of {asked}")?;
                }
            }
            (last, airports) = (Some(place), airports + 1);
        }
        assert!(airports <= self.unit_count, "an airport a unit at most");
        assert!(usize::from(player) < crate::world::PLAYER_COUNT_MAX, "a player slot");
        Ok(())
    }

    /// The trailer (module docs, 3). The queue's messages are 0 **[likely]**: the dump is
    /// written as the tick is taken from the queue, and every peer's file read shows 0.
    fn dump_trailer(&self, counters: OriginalCounters, out: &mut dyn Write) -> Result {
        let ticks = self.tick();
        let current = ticks.wrapping_add(counters.physics_ticks_loaded);
        let lines: [(&str, i32); 8] = [
            ("Dumped on PT", signed(ticks.wrapping_add(counters.ticks_run_loaded))),
            ("Current PT", signed(current)),
            ("Continent Manager Checksum:", 0),
            ("Overall Checksum:", 0),
            ("this->mRandomNumberGenerator.GetSeed():", signed(self.random_state())),
            ("Number of user-input messages processed:", signed(counters.messages)),
            ("Number of Messages in Server Queue:", 0),
            ("Number of CT Physics Ticks To Process:", 0),
        ];
        for (label, value) in lines {
            writeln!(out, "{PREFIX} ******* {label} {value} *******")?;
        }
        assert!(current >= ticks || counters.physics_ticks_loaded > 0, "counted on");
        assert_eq!(lines.len(), 8, "the eight lines of 00545ebf");
        Ok(())
    }
}

/// A complex unit's first lines (005eb579): its id, owner, object, tile, hit points and
/// action, and that it has no active group when it has none. Nothing counts the times updated
/// (`+0x304`): every dump of the original's shows 0.
fn dump_unit(
    (id, owner, object): (u32, u8, u16),
    (x, y): (i32, i32),
    (hit_points, action): (i32, u16),
    group: u16,
    out: &mut dyn Write,
) -> Result {
    writeln!(out)?;
    writeln!(out, "{PREFIX}  **************  Unit ID: {id:08x}  *************")?;
    writeln!(out, "{PREFIX}  Times Updated:      0")?;
    writeln!(out, "{PREFIX}  Owner:              {owner:2}")?;
    writeln!(out, "{PREFIX}  Object Type:        {object:4}")?;
    writeln!(out, "{PREFIX}  Tile (x):           {x:4}")?;
    writeln!(out, "{PREFIX}  Tile (y):           {y:4}")?;
    writeln!(out, "{PREFIX}  Hit Points:         {hit_points:6}")?;
    writeln!(out, "{PREFIX}  Action:             {action:6}")?;
    // A unit in a group prints the group's action, which the port does not keep **[port]**.
    if group == crate::active_groups::NO_GROUP {
        writeln!(out, "{PREFIX}  This unit has no active group")?;
    }
    assert!(usize::from(owner) < rts_engine::PLAYER_COUNT_MAX, "a player");
    assert!(x == scenario::players::OFF_MAP || x >= 0, "a tile or off the map");
    Ok(())
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;

    /// Room for any unit's lists.
    fn room() -> std::vec::Vec<u8> {
        std::vec![0; ROOM_BYTES]
    }

    /// A shot in the air is a complex unit on the original's list: its first lines are there,
    /// its launcher's owner, its class and Advance.
    #[test]
    fn a_shot_in_the_air_is_dumped() {
        let mut fixture = crate::world::tests::Fixture::new();
        fixture.players = 3;
        (fixture.classes[1].unit_class, fixture.classes[1].range) = (5, 4.0);
        fixture.classes[1].projectile = 3;
        (fixture.classes[3].unit_class, fixture.classes[3].acceleration) = (9, 2.0);
        let mut world = fixture.world(7);
        let archer = world.spawn(1, 1, 3.5, 6.5, None).unwrap();
        let target = world.spawn(2, 1, 7.5, 6.5, None).unwrap();
        world.set_war(1, 2, true);
        world.strike(world.index_of(archer).unwrap(), world.index_of(target).unwrap());
        let shot = world.projectile_ids().next().expect("in the air");
        let counters = OriginalCounters::default();
        let mut text = std::string::String::new();
        world.write_out_of_sync_dump(counters, &mut room(), &mut text).unwrap();
        let unit = std::format!("Unit ID: {shot:08x} ");
        let lines = text.lines().skip_while(|l| !l.contains(&unit)).take(8);
        let ends: std::vec::Vec<&str> =
            lines.map(|l| l.rsplit(' ').next().unwrap_or_default()).collect();
        assert_eq!((ends[2], ends[3], ends[7]), ("1", "3", "10003"), "{ends:?}");
    }

    /// A hand-built world's dump: a section for each player (nature's and the one player's,
    /// their selections and groups empty, their controls' room 0), one complex unit's lines in
    /// the original's spacing (the tree, simple, is not on the list), and the trailer with the
    /// generator's state, the messages counted and the ticks restored added to the current PT.
    #[test]
    fn a_world_dumps_its_players_units_and_counters() {
        let mut fixture = crate::world::tests::Fixture::new();
        fixture.classes[1].unit_class = 2;
        let mut world = fixture.world(1);
        world.spawn(1, 1, 2.5, 3.5, Some(40)).unwrap();
        world.spawn(0, 3, 4.5, 4.5, None).unwrap();
        let counters =
            OriginalCounters { messages: 3, physics_ticks_loaded: 45, ticks_run_loaded: 9 };
        let mut text = std::string::String::new();
        world.write_out_of_sync_dump(counters, &mut room(), &mut text).unwrap();
        let lines: std::vec::Vec<&str> = text.lines().collect();
        let players = lines.iter().filter(|l| l.contains("Player Number:")).count();
        assert_eq!(players, usize::from(world.player_count()));
        assert!(
            lines.contains(&"OUT OF SYNCH DUMP:  **************  Player Number: 1  *************")
        );
        assert!(lines.contains(
            &"OUT OF SYNCH DUMP:  **************  Selected Group Count: 0  *************"
        ));
        let cargo = "EEAirTrafficControl::DumpOOSInformation - The max cargo weight is 0";
        assert_eq!(lines.iter().filter(|l| **l == cargo).count(), 2 * players, "two controls");
        let id = std::format!("{:08x}", world.units[0].id);
        let unit = std::format!("OUT OF SYNCH DUMP:  **************  Unit ID: {id}  *************");
        let at = lines.iter().position(|l| *l == unit).expect("the fighter's block");
        assert_eq!(lines[at + 2], "OUT OF SYNCH DUMP:  Owner:               1");
        assert_eq!(lines[at + 3], "OUT OF SYNCH DUMP:  Object Type:           1");
        assert_eq!(lines[at + 4], "OUT OF SYNCH DUMP:  Tile (x):              2");
        assert_eq!(lines[at + 5], "OUT OF SYNCH DUMP:  Tile (y):              3");
        assert_eq!(lines[at + 6], "OUT OF SYNCH DUMP:  Hit Points:             40");
        let action =
            std::format!("OUT OF SYNCH DUMP:  Action:             {:6}", world.units[0].action);
        assert_eq!(lines[at + 7], action);
        assert_eq!(lines[at + 8], "OUT OF SYNCH DUMP:  This unit has no active group");
        assert_eq!(lines.iter().filter(|l| l.contains("Unit ID")).count(), 1, "the tree is simple");
        let state = [
            "OUT OF SYNCH DUMP:  ************** GOAL Queue(     0) Number Of Goals(     0) \
             *************",
            "OUT OF SYNCH DUMP:  Collision Tile (x): -10000",
            "OUT OF SYNCH DUMP:  Model Location (x): 2.500000",
            "OUT OF SYNCH DUMP:  Trans (1,3):        3.500000",
            "OUT OF SYNCH DUMP:  Trans (3,3):        1.000000",
            "OUT OF SYNCH DUMP:  Waypoint Size:0",
        ];
        for line in state {
            assert!(lines[at..].contains(&line), "{line:?}");
        }
        let tail = &lines[lines.len() - 8..];
        assert_eq!(
            tail[0],
            std::format!("OUT OF SYNCH DUMP: ******* Dumped on PT {} *******", world.tick() + 9)
        );
        assert_eq!(
            tail[1],
            std::format!("OUT OF SYNCH DUMP: ******* Current PT {} *******", world.tick() + 45)
        );
        assert_eq!(
            tail[4],
            "OUT OF SYNCH DUMP: ******* this->mRandomNumberGenerator.GetSeed(): 1 *******"
        );
        assert_eq!(
            tail[5],
            "OUT OF SYNCH DUMP: ******* Number of user-input messages processed: 3 *******"
        );
        assert_eq!(
            tail[7],
            "OUT OF SYNCH DUMP: ******* Number of CT Physics Ticks To Process: 0 *******"
        );
    }
}
