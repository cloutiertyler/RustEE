//! Unit ids the original spends on objects the port keeps outside its unit table
//! (`notes/units.md` 2.2).
//!
//! The original makes a town's patrol points at the start and every point a patrol adds as
//! units (object 223, `PathPoint`, made by `EEPPatrolGroup::CreatePoint_00552947` through the
//! object factory, owned by the group's player). Each such unit takes its owner's next serial
//! when the world's pending-add drain numbers it, in the order made (`notes/parity.md` 7.11:
//! neoee-7's four town points took 0x020000c8 to cb in tick 1). The port keeps the points as
//! tiles (`crate::patrol`, `crate::start`), so it takes the same serials here without a unit,
//! and every unit made after them carries the id the original gives it: the original's messages
//! name units by those ids. (The runway pieces an airport made in play lays are units now,
//! `crate::runway_pieces`.)
//!
//! Each point keeps its id, so the Delete command can name it (`World::kill_patrol_point`); a
//! killed point is never activated, so it never dies further and is never deleted.

use crate::patrol::Point;
use crate::start::TownPoint;
use crate::world::World;

/// The idle a PathPoint is made in, which it keeps: its animation's index (7, or 8 for the
/// alternate) and the milliseconds of its hold already waited (`+0x2fc`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct MadeIdle {
    pub(crate) animation: u8,
    pub(crate) hold: u32,
}

impl MadeIdle {
    /// The first idle with nothing waited.
    pub(crate) const FIRST: MadeIdle = MadeIdle { animation: 7, hold: 0 };
}

impl Default for MadeIdle {
    fn default() -> MadeIdle {
        MadeIdle::FIRST
    }
}

impl World<'_> {
    /// Takes `count` serials of `owner` for units the port does not make.
    pub(crate) fn reserve_serials(&mut self, owner: u8, count: u32) {
        let next = &mut self.serials[usize::from(owner)];
        let before = *next;
        *next = next.saturating_add(count).min(crate::units::SERIAL_MAX);
        assert!(*next >= before, "serials only grow");
        assert!(*next <= crate::units::SERIAL_MAX, "inside the id's serial");
    }

    /// The id of a path point of `owner`'s, a unit the port does not make: its next serial,
    /// taken. The point joins `owner`'s unit list as its unit would (`crate::owner_lists`).
    pub(crate) fn take_id(&mut self, owner: u8) -> u32 {
        let serial = self.serials[usize::from(owner)];
        self.reserve_serials(owner, 1);
        assert!(serial <= crate::units::SERIAL_MAX, "inside the id's serial");
        assert!(usize::from(owner) < crate::world::PLAYER_COUNT_MAX, "a player slot");
        let id = u32::from(owner) << 24 | serial;
        self.list_point_made(owner, id);
        id
    }

    /// `owner`'s next serial as a file keeps it (`RTSPlayer::Load` 0055fc01 restores `+0x458`):
    /// past every unit the file holds, and past those made and deleted before the save, so a
    /// unit made in play takes the serial the original's would. The units restored with their
    /// ids also move it past each (`World::spawn_with_id`); the greater wins. A serial outside
    /// an id's 24 bits is refused.
    pub(crate) fn restore_next_serial(
        &mut self,
        owner: u8,
        next: u32,
    ) -> Result<(), crate::player_records::Refused> {
        if next > crate::units::SERIAL_MAX {
            return Err(crate::player_records::Refused);
        }
        let kept = &mut self.serials[usize::from(owner)];
        *kept = (*kept).max(next);
        assert!(*kept >= next, "at least the file's");
        assert!(*kept <= crate::units::SERIAL_MAX, "inside the id's serial");
        Ok(())
    }

    /// The serials of the town points the start made (`crate::start`), owner by owner in the
    /// order made, as tick 1's drain numbers them: each point keeps its id, and one numbered
    /// already is passed over, and so is a stray, whose unit keeps the id -1 it was made with
    /// **[sure: three stay ffffffff in NeoEE's dump after 331 ticks, and the new player's own
    /// points take the serials right after its units, `cargo oracle hunt`, 2026-12-22]**.
    pub(crate) fn reserve_town_point_serials(&mut self) {
        let count = self.town_points().len();
        for at in 0..count {
            let TownPoint { owner, id, stray, .. } = self.town_points()[at];
            if id != 0 || stray {
                continue;
            }
            self.patrols.town.points[at].id = self.take_id(owner);
        }
        assert!(count <= crate::start::TOWN_POINTS_MAX, "a bounded table");
        assert_eq!(self.town_points().len(), count, "no point made here");
    }

    /// Adds a point at `tile` to patrol group `group` for player `owner`: at the end
    /// (`AddPoint_00552616`, where the first point's tile closes the loop and makes none), or
    /// right after point `previous` (`InsertPointAfter_005528d3`). A new point is a PathPoint
    /// of `owner`'s, made through `CreatePoint_00552947` with its three draws
    /// ([`World::draw_point_made`]), which takes a serial. Returns whether a point was made: not
    /// when the click closed the loop. Orders go through [`World::put_patrol_point`], which keeps
    /// the goals on their points.
    pub(crate) fn add_patrol_point(
        &mut self,
        group: u8,
        tile: (u16, u16),
        (owner, previous): (u8, Option<u16>),
    ) -> bool {
        assert!(usize::from(owner) < crate::world::PLAYER_COUNT_MAX, "a player slot");
        self.add_listed_patrol_point(group, tile, (owner, previous)).is_some()
    }

    /// [`World::add_patrol_point`], giving the new point's place on the world's list
    /// (`crate::unit_list`) and the idle it was made in; `None` when the click closed the loop.
    pub(crate) fn add_listed_patrol_point(
        &mut self,
        group: u8,
        tile: (u16, u16),
        (owner, previous): (u8, Option<u16>),
    ) -> Option<(u16, MadeIdle)> {
        let before = self.patrols[usize::from(group)].count;
        let at = previous.map_or(before, |p| p + 1);
        let made = match previous {
            Some(_) => {
                self.patrols.insert(group, at, tile);
                true
            }
            None => self.patrols.add(group, tile),
        };
        let after = self.patrols[usize::from(group)].count;
        assert_eq!(after, before + u16::from(made), "one point a click, or the loop closed");
        if !made {
            return None;
        }
        let idle = self.draw_point_made(owner);
        let id = self.take_id(owner);
        let height = self.path_point_height(tile);
        let listed = self.contacts.listings;
        // A town's points are in its table, which keeps their idles.
        let kept = if self.patrols[usize::from(group)].town { MadeIdle::FIRST } else { idle };
        let point = &mut self.patrols.points_mut(group)[usize::from(at)];
        *point = Point { tile, id, height, listed, idle: kept, killed: false };
        assert_eq!(id >> 24, u32::from(owner), "its owner's");
        Some((self.list_point(tile), idle))
    }

    /// The draws of a PathPoint made by `CreatePoint_00552947`, as the start's town points draw
    /// them (`crate::start`, `notes/parity.md` 7.10): the factory's bob phase
    /// (`EEComplexUnit::Reset` 005ece5a), then Idle's entry (0061ad41): the fraction that picks
    /// the idle animation and the hold drawn inside its loop delay. Returns both; the first idle
    /// with no draw when the rules lack the PathPoint class (only test fixtures do).
    fn draw_point_made(&mut self, owner: u8) -> MadeIdle {
        let class = usize::from(crate::start::PATH_POINT);
        if self.rules.classes.get(class).is_none_or(|c| !c.present) {
            return MadeIdle::default();
        }
        let _phase = self.random_fraction();
        let pick = self.random_fraction();
        let kind = self.kind(owner, crate::start::PATH_POINT);
        let (which, animation) = if pick < 0.5 || kind.shoots_high {
            (crate::animation::IDLE, 7)
        } else {
            (crate::animation::IDLE_ALTERNATE, 8)
        };
        let delay = kind.animations[usize::from(which)].loop_delay_milliseconds;
        let hold = self.random_integer(0, delay.min(crate::world::RANDOM_INTEGER_MAX));
        assert!(hold <= delay, "inside the delay");
        assert!((0.0..1.0).contains(&pick), "a fraction");
        MadeIdle { animation, hold }
    }

    /// The patrol orders' points in the original's checksum: each a complex unit of 1 hit point
    /// on its tile, those of the live groups and of the groups the port has released, whose
    /// points the original keeps (each holds a counted reference to its group, so the group
    /// outlives every goal; `notes/actions.md` 5.4).
    pub(crate) fn patrol_points_term(&self) -> u32 {
        let mut sum = self.patrols.retired_term;
        let mut live = 0u32;
        for (.., points) in self.patrols.live().filter(|(_, group, _)| !group.town) {
            sum = sum.wrapping_add(points_term(points));
            live += 1;
        }
        assert!(crate::map::index(live) <= crate::patrol::GROUPS_MAX, "a bounded table");
        assert!(live > 0 || sum == self.patrols.retired_term, "no group, the retired alone");
        sum
    }
}

impl World<'_> {
    /// The Delete command (`EEMKillUnit::Execute` 004b7ed0) on `player`'s patrol point `id`,
    /// which it takes even without hit points: `EEComplexUnit::Kill` (005ed43f) acts only on a
    /// point that has its 1 hit point, and `EEUnit::Kill` (00616c31) takes it away. The kill
    /// asks to activate the inert point, but `ActivateUnit` (00530896) refuses object 0xdf, so
    /// it never runs Dying, never reaches Dead and is never deleted: it stays in its group, which
    /// a patrol still walks, and in the checksum with no hit points. Returns whether a point of
    /// the player's has the id **[gap: its kind's statistics row (`FUN_0055dd66`)]**.
    pub(crate) fn kill_patrol_point(&mut self, player: u8, id: u32) -> bool {
        if id >> 24 != u32::from(player) {
            return false;
        }
        let town = &mut self.patrols.town;
        let count = usize::from(town.count);
        let named = |p: &&mut TownPoint| p.id == id && p.owner == player;
        if let Some(point) = town.points[..count].iter_mut().find(|p| named(p) && !p.dropped()) {
            point.killed = true;
            return true;
        }
        let live = (0u8..).zip(self.patrols.iter()).filter(|(_, g)| g.live);
        let holding = live.map(|(slot, _)| slot).find_map(|slot| {
            let at = self.patrols.points(slot).iter().position(|p| p.id == id)?;
            Some((slot, at))
        });
        if let Some((slot, at)) = holding {
            self.patrols.points_mut(slot)[at].killed = true;
            return true;
        }
        assert!(count <= crate::start::TOWN_POINTS_MAX, "a bounded table");
        false
    }
}

/// The checksum terms of a group's `points`: each one's hit points (1, or none once killed) plus
/// its tile (`EEComplexUnit::GetChecksum` 005ec507).
pub(crate) fn points_term(points: &[Point]) -> u32 {
    let mut sum = 0u32;
    for point in points {
        let tile = (i32::from(point.tile.0), i32::from(point.tile.1));
        sum = sum.wrapping_add(crate::parity::unit_term(i32::from(!point.killed), tile));
    }
    assert!(points.len() <= crate::patrol::POINTS_MAX, "a group's points");
    assert!(!points.is_empty() || sum == 0, "none, nothing");
    sum
}

#[cfg(test)]
mod tests {
    extern crate std;
    use crate::world::tests::Fixture;

    /// A patrol point added to a group takes its owner's next serial, as the original's
    /// PathPoint unit does, so the next unit made carries the original's id; a click that
    /// closes the loop makes no point and takes none.
    #[test]
    fn patrol_points_take_serials() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(1);
        let soldier = world.spawn(1, 1, 5.5, 5.5, None).unwrap();
        let group = world.new_patrol_group(1).unwrap();
        assert!(world.add_patrol_point(group, (6, 6), (1, None)));
        assert!(world.add_patrol_point(group, (8, 6), (1, None)));
        assert!(!world.add_patrol_point(group, (6, 6), (1, None)), "closes the loop");
        let next = world.spawn(1, 1, 7.5, 7.5, None).unwrap();
        assert_eq!(next, soldier + 3, "two points between them");
    }

    /// A file's next serial (`RTSPlayer::Load` 0055fc01, `+0x458`) is where the units made in
    /// play continue, past the serials of units deleted before the save; a unit restored with
    /// a later id still moves it past itself, and a serial beyond an id's 24 bits is refused.
    #[test]
    fn a_files_next_serial_is_kept() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(1);
        world.spawn_with_id(1, 1, (5.5, 5.5), None, 1 << 24 | 4).unwrap();
        assert!(world.restore_next_serial(1, 9).is_ok());
        let made = world.spawn(1, 1, 6.5, 5.5, None).unwrap();
        assert_eq!(made, 1 << 24 | 9, "the file's next serial, not 5");
        assert!(world.restore_next_serial(1, 3).is_ok(), "a lower one changes nothing");
        assert_eq!(world.spawn(1, 1, 7.5, 5.5, None).unwrap(), 1 << 24 | 10);
        assert!(world.restore_next_serial(1, 1 << 24).is_err(), "past the id's serial");
    }

    /// Each point a patrol makes draws three times, as a made PathPoint does, and adds 1 plus
    /// its tile to the original's checksum; a click closing the loop draws nothing. A group the
    /// port releases keeps its points' terms, as the original keeps its points.
    #[test]
    fn patrol_points_draw_and_count() {
        let mut fixture = Fixture::new();
        let point = usize::from(crate::start::PATH_POINT);
        while fixture.classes.len() <= point {
            fixture.classes.push(crate::classes::Class::default());
        }
        fixture.classes[point].present = true;
        fixture.classes[point].hit_points = 1;
        let mut world = fixture.world(1);
        let counters = crate::parity::OriginalCounters::default();
        let group = world.new_patrol_group(1).unwrap();
        let state = world.random_state();
        assert!(world.add_patrol_point(group, (6, 6), (1, None)));
        assert!(world.add_patrol_point(group, (8, 6), (1, None)));
        let drawn = world.random_state();
        assert_ne!(drawn, state, "the points drew");
        assert!(!world.add_patrol_point(group, (6, 6), (1, None)), "closes the loop");
        assert_eq!(world.random_state(), drawn, "closing draws nothing");
        assert_eq!(world.patrol_points_term(), (1 + 12) + (1 + 14));
        let before = world.original_checksum(counters);
        world.release_patrol_groups();
        assert!(world.patrol_group(group).is_none(), "the unused group is released");
        assert_eq!(world.patrol_points_term(), 28, "its points still count");
        assert_eq!(world.original_checksum(counters), before);
    }

    /// A point that an order puts on a town's group joins the town's table in the idle it drew,
    /// as the town's own points do (`CreatePoint_00552947` makes both), so the game can be saved
    /// and the save read back: both idles come up, each with its hold.
    #[test]
    fn a_point_ordered_on_a_town_s_group_is_saved_in_its_idle() {
        let land = || {
            let mut fixture = Fixture::sized(32);
            let point = usize::from(crate::start::PATH_POINT);
            while fixture.classes.len() <= point {
                fixture.classes.push(crate::classes::Class::default());
            }
            let class = &mut fixture.classes[point];
            (class.present, class.hit_points) = (true, 1);
            for which in [crate::animation::IDLE, crate::animation::IDLE_ALTERNATE] {
                class.animations[usize::from(which)].loop_delay_milliseconds = 5000;
            }
            fixture
        };
        let (mut first, mut second) = (land(), land());
        let mut world = first.world(1);
        let group = world.new_patrol_group(1).unwrap();
        world.patrols[usize::from(group)].town = true;
        for x in 6..22 {
            assert!(world.put_patrol_point((1, group), (x, 6), None), "the group takes it");
        }
        let seen = |animation: u8| {
            world
                .town_points()
                .iter()
                .any(|p| p.animation == animation && (1..=5000).contains(&p.carried_milliseconds))
        };
        assert!(seen(7) && seen(8), "both idles, each part way through its hold");
        let mut bytes = std::vec![0u8; 1 << 22];
        let length = crate::save::save_game(&world, None, &mut bytes).unwrap();
        let mut loaded = second.world(1);
        crate::save::load_game(&mut loaded, None, &bytes[..length as usize]).unwrap();
        assert!(loaded.town_points() == world.town_points(), "every point as it was");
        assert_eq!(loaded.checksum(), world.checksum(), "one world");
    }

    /// Each point a patrol makes stands on the world's list on its tile, before the units of an
    /// equal column, and stays when it is killed and when its group is released; a save keeps
    /// it, and what it left free. A save whose list has the projectiles' places alone, as before
    /// version 319, gets its live groups' points placed.
    #[test]
    fn patrol_points_stand_on_the_world_s_list() {
        let land = || {
            let mut fixture = Fixture::new();
            fixture.classes[1].unit_class = 5;
            fixture
        };
        let (mut first, mut second) = (land(), land());
        let mut world = first.world(1);
        let soldier = world.spawn(1, 1, 6.5, 5.5, None).unwrap();
        let unit = world.index_of(soldier).unwrap();
        let group = world.new_patrol_group(1).unwrap();
        assert!(world.add_patrol_point(group, (6, 6), (1, None)));
        assert!(world.add_patrol_point(group, (8, 6), (1, None)));
        assert!(!world.add_patrol_point(group, (6, 6), (1, None)), "closes the loop");
        assert_eq!(world.unit_list.len(), 3, "two points and the soldier");
        let before = world.unit_list.previous(unit).expect("the first point");
        let after = world.unit_list.next(unit).expect("the second");
        assert_eq!(world.unit_list.projectile_tile(before), (6, 6));
        assert_eq!(world.unit_list.projectile_tile(after), (8, 6));
        world.order_delete(1, soldier + 1);
        let mut bytes = std::vec![0u8; 1 << 22];
        let length = crate::save::save(&world, &mut bytes).unwrap() as usize;
        let mut loaded = second.world(1);
        crate::save::load(&mut loaded, &bytes[..length]).unwrap();
        crate::digest::assert_loaded(&loaded, &mut world);
        assert_eq!(loaded.unit_list.next(unit), Some(after), "on the list again");
        world.release_patrol_groups();
        assert_eq!(world.unit_list.len(), 3, "a released group's points stay");
        // As an older save's load places them: the list without points, then with them.
        loaded.unit_list.remove(before);
        loaded.unit_list.remove(after);
        assert_eq!(loaded.list_older_points(), 2, "each point of the live group");
        assert_eq!(loaded.unit_list.len(), 3);
        assert!(loaded.unit_list.sorted(), "in the columns' order");
    }

    /// A patrol point keeps the id it took, and the Delete command on it takes its hit point
    /// away but leaves it in its group, which a patrol still walks: it is never activated, so it
    /// never dies further. A second Delete does nothing; another player's command is refused.
    #[test]
    fn a_deleted_patrol_point_stays_without_hit_points() {
        let mut fixture = Fixture::new();
        fixture.players = 3;
        let mut world = fixture.world(1);
        let soldier = world.spawn(1, 1, 5.5, 5.5, None).unwrap();
        let group = world.new_patrol_group(1).unwrap();
        assert!(world.add_patrol_point(group, (6, 6), (1, None)));
        assert!(world.add_patrol_point(group, (8, 6), (1, None)));
        let ids = [0, 1].map(|at| world.patrols.points(group)[at].id);
        assert_eq!(ids, [soldier + 1, soldier + 2], "the serials they took");
        assert_eq!(world.patrol_points_term(), (1 + 12) + (1 + 14));
        world.order_delete(2, ids[1]);
        assert_eq!(world.patrol_points_term(), (1 + 12) + (1 + 14), "not player 2's");
        world.order_delete(1, ids[1]);
        assert_eq!(world.patrol_points_term(), (1 + 12) + 14, "no hit point left");
        world.order_delete(1, ids[1]);
        assert_eq!(world.patrol_points_term(), (1 + 12) + 14, "killed once");
        assert_eq!(world.patrols[usize::from(group)].count, 2, "still in its group");
        assert_eq!(world.patrol_point((group, 1), None), (8, 6));
    }
}
