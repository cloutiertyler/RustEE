//! A person on a file's computer seat (`EEWorld::ReplaceComputerPlayerWithHuman_0052da13`,
//! `notes/players.md` 17).
//!
//! When a person takes a slot whose player the scenario or saved game makes a computer player,
//! `CreateGame_0052599b` marks its AI (`+0xf03 = 1`, at 00526612), and `CreatePlayers_0052f327`,
//! on its second pass over the players (only for a loaded file, the world's `+0x4fc`), runs each
//! player's slot 8 (`EEComputerPlayer::Update` 0043d8ed, the post-load repair) and then, for a
//! marked one, replaces it with an `EEHumanPlayer` carrying its state. In its order
//! **[sure for the calls, read 2026-12-03]**:
//!
//! 0. The old player's slot 8 has just given its towns their patrol points (`crate::start`),
//!    units still waiting to be added to its list. So the copy below, which walks that list,
//!    neither takes them nor deletes them: they stay, besides the points the new player's own
//!    towns make in step 9 (`TownPoint::stray`). Its towns hold no walls, which join only a
//!    person's (`crate::town_list`), so a town centre in a ring of walls makes no point here,
//!    and one a corner of the ring in step 9 ([`World::refresh_replaced_groups`]; five points
//!    before the first tick and not ten, `cargo oracle replay --draws`, 2026-12-22).
//! 1. The world's queued placements are flushed (`RTSWorld::FlushQueuedPlacements` 0053b8ac):
//!    every unit the first pass queued, all players' (or the previous replacement's), takes its
//!    place on the world's list.
//! 2. A new `EEHumanPlayer` (0xb60 bytes, 004a0141, which draws nothing) gets the old player's
//!    state through a memory file: `EEPlayer::Save` (0055aaa8) and `EEPlayer::Load` (005575f3),
//!    which restores its units with their ids (`EEPlayer::RestoreUnit` 00558cdd). Each is made
//!    first, by its class's slot 14 (`EEUnitClass::CreateUnitAtTile` 0061ed60 →
//!    `NewComplexUnit` 005ea105), which draws its bob phase, and then takes the record's: one
//!    draw a complex unit **[sure: 21 draws for 21 units, the original's draws before tick 0
//!    with their callers, `cargo oracle replay --draws`, 2026-12-22]**.
//!    The copy is saved before the file's ratios are turned back, so its hit points come out
//!    near 1,065 million (`World::convert_loaded_ratios`).
//! 3. Each of the old player's units, in its list's order (`+0x450`), is taken off the map
//!    (`MarkUnitOffMap_005331a9` when `+0x30` is set), sent its slot 24 and queued for delete
//!    (`RTSPlayer::QueueUnitForDelete` 0055fd76); `EEPlayer::DeleteQueuedUnits` (0055f947)
//!    unlinks them all from the world's list, and the old player is reset (slot 3). The world's
//!    queue of placements (`+8`) is emptied, which the flush left empty already.
//!    Slot 24 is `Kill` (005ed43f), whose end gives up the unit's place on a resource
//!    (005f007a), so each unit that held one draws once to wake a citizen waiting there
//!    (`FUN_00630e9c`, `crate::behavior::places`) **[sure: one draw, 0052dac4 < 005ed66f <
//!    005f00bb, before those of step 8, `cargo oracle replay --draws`, 2026-12-22]**.
//!    **[port]** The draw alone: the one woken is not, which shows only where another player's
//!    citizen waits on the same resource, since the seat's own waiter is an old unit too.
//! 4. Every player's sight list (`+0x888`, `crate::sharing`): the replaced player's entries are
//!    copied to the new one; every other player that lists the old player drops it
//!    (`EEPlayer::RemoveFromList888_0055940d`) and appends the new one.
//! 5. The seven classes' media references are moved (`UnitClassReleaseMediaReference_00628285`,
//!    `UnitClassAddMediaReference_00627d0f`): the display's only.
//! 6. The new player takes the slot (`RTSWorld::SetPlayer` 0053ba03, which deletes the old one)
//!    and its tree (`EETechTree::SetPlayer` 005bc93e).
//! 7. Each of the new player's units (its vector `+0x18`, in the order the load restored them)
//!    refreshes its tile pointer (`RefreshUnitTilePointer_00628f47`) and is queued for the world
//!    with no hint (`QueueUnitForWorldAdd_0053b8e7`).
//! 8. Its slot 3, then its tree's start (`EETechTree::SetUpAtGameStart` 005bc173, under the
//!    loading flag): the starting epochs and the stored ones replayed afresh, each reaching the
//!    player's hook, now a human's (`EEPlayer::OnTechResearched` 0055a569), which catches up
//!    every computer player in slots 1 to the players in use (`ScheduleEpochCatchUp` 00431533,
//!    one draw each). Every slot is filled by now, so the computer players above the seat are
//!    caught up too, where the first pass found only those below.
//! 9. Each unit's slots 22 and 25 and the class resources (display), then the new player's
//!    slot 8, `EEPlayer::Update` (0055a091), which builds its towns again from its units under
//!    the loading flag, and gives each its patrol points, three draws each.
//!
//! After the pass, `CreatePlayers` flushes the queue again (0053b8ac), so the seat's units take
//! their places last, each with no hint: before every unit of its key, so the last restored
//! comes first among its key's units, and all of them before the other players' there. The
//! set-up rebuilds the active list from the world's list (`FUN_00530989`, `crate::active`), so
//! the tick visits the seat's units after the others of their column. And the player now has no
//! AI (`+0x9b4` null): the set-up gives its towns their patrol points (`crate::set_up`) and the
//! start restarts no computer player there (`crate::computer_restart`).
//!
//! The port ([`World::seat_people`] before the load, [`World::replace_seated_computers`] from
//! `crate::original::load_named` once the file is in, before the set-up): the seat's computer
//! kind is cleared, as are the favorites its first replay drew (a human has none); the catch-up
//! draws of step 8 are made, epoch by epoch for the epochs its tree holds researched, each over
//! the computer players still in their slots; and its units leave the world's list and are
//! placed again in table order (the order the load restored them) with no hint. The rest is
//! state the port keeps once: the units keep their slots, ids and fields, as the copy does, the
//! towns are rebuilt from the same units in the same order **[likely: the same towns]**, and
//! the sight lists are derived in slot order (`crate::sharing`); the same list orders a
//! player's allies (`crate::teams`), where the seat goes to the end of each other player's
//! (`World::seat_goes_to_the_back`). The repair pass of
//! step 1's slot 8 re-picks a favorite only when the file's names no class (`notes/world.md` 7).

use crate::world::{PLAYER_COUNT_MAX, World};

impl World<'_> {
    /// The slots a person takes, one bit each, before a file is loaded
    /// (`crate::original::load`): each that the file makes a computer player is replaced by a
    /// human one as the load ends ([`World::replace_seated_computers`]). The world's slot is
    /// nobody's.
    pub fn seat_people(&mut self, seats: u32) {
        assert!(self.units().is_empty(), "before the file's units are in");
        assert_eq!(self.tick(), 0, "before the game");
        self.seated = seats & !1 & low_bits(PLAYER_COUNT_MAX);
        assert_eq!(self.seated & 1, 0, "the world's slot is nobody's");
    }

    /// Makes the next file's load keep its computer players' units on cliffs
    /// (`crate::original`'s strandings, 0043d8ed): for a check that compares a loaded world with
    /// the file as the original wrote it, before its own load would have stranded them.
    pub fn keep_cliff_strandings(&mut self) {
        assert!(self.units().is_empty(), "before the file's units are in");
        self.cliff_strandings_off = true;
        assert!(self.cliff_strandings_off, "kept");
    }

    /// Keeps a game saved in play as its file has it when it loads: the records alone, without
    /// the set-up and the start that follow in the original, which move the computer players'
    /// pooled units, make the towns' patrol points and draw. For a check against the file.
    pub fn keep_as_saved(&mut self) {
        assert!(self.units().is_empty(), "asked before the file is loaded");
        self.as_saved = true;
        assert!(self.as_saved, "kept");
    }

    /// The slots whose file's computer player a person took ([`World::seat_people`]), one bit
    /// each.
    pub fn replaced_seats(&self) -> u32 {
        assert_eq!(self.replaced & 1, 0, "the world's slot is nobody's");
        assert_eq!(self.replaced & self.computer_kinds, 0, "a replaced seat is no computer's");
        self.replaced
    }

    /// `CreatePlayers_0052f327`'s replacements (`ReplaceComputerPlayerWithHuman_0052da13`), in
    /// slot order, for each seat a person took whose file's player is a computer player in use;
    /// see the module's note. `places` is how many of each player's units hold a place on a
    /// resource in the file. Returns the slots replaced, one bit each.
    pub(crate) fn replace_seated_computers(&mut self, places: &[u32; PLAYER_COUNT_MAX]) -> u32 {
        let seats = core::mem::take(&mut self.seated);
        let mut replaced = 0u32;
        for slot in 1..self.players_in_use.min(self.player_count()) {
            // The pass runs each player's slot 8 in its turn; those up to the first seat had
            // theirs as the file loaded (`World::refresh_loaded_town_groups`).
            let seat = seats >> slot & 1 != 0 && self.loaded_computer(slot);
            if replaced != 0 && !self.as_saved {
                if seat {
                    self.refresh_replaced_groups(slot);
                } else {
                    self.refresh_town_groups(slot);
                }
                self.draw_repair(slot);
            }
            if !seat {
                continue;
            }
            self.replace_computer_player(slot, places[usize::from(slot)]);
            replaced |= 1 << slot;
        }
        assert_eq!(self.seated, 0, "the seats are taken once");
        assert_eq!(replaced & !seats, 0, "only a seat a person took");
        replaced
    }

    /// Whether the pass will replace `slot`'s player ([`World::replace_seated_computers`]).
    pub(crate) fn seat_is_replaced(&self, slot: u8) -> bool {
        let replaced = self.seated >> slot & 1 != 0 && self.loaded_computer(slot);
        assert!(!replaced || slot != 0, "the world's slot is nobody's");
        assert!(!replaced || slot < self.player_count(), "a player");
        replaced
    }

    /// Step 2's draws: each complex unit of `slot`'s, its shots and their remains among
    /// them, is made before it takes its record, and draws a bob phase. Returns how many.
    fn draw_copied_units(&mut self, slot: u8) -> u32 {
        let units = self.units().iter().filter(|u| u.owner == slot && !u.deleted).count();
        let shots = self.shots().iter().filter(|s| s.source.owner == slot).count();
        let remains = self.remains().iter().filter(|r| r.owner == slot).count();
        let copied = u32::try_from(units + shots + remains).expect("bounded tables");
        for _ in 0..copied {
            self.draw_bob_phase();
        }
        assert!(copied >= u32::try_from(units).expect("bounded"), "every unit");
        assert!(self.recording.loading, "under the loading flag");
        copied
    }

    /// Step 9's points: the new player's towns are new, with no group, and make their own; the
    /// old ones' are strays.
    fn make_seat_points(&mut self, slot: u8) {
        let count = usize::from(self.patrols.town.count);
        for point in self.patrols.town.points[..count].iter_mut().filter(|p| p.owner == slot) {
            point.stray = true;
        }
        self.town_lists.ungroup(slot);
        self.refresh_town_groups(slot);
        assert!(usize::from(self.patrols.town.count) >= count, "points are only made");
        assert!(self.town_points()[..count].iter().all(|p| p.owner != slot || p.stray));
    }

    /// The replacement of computer player `slot`, `places` of whose units hold a place on a
    /// resource, by a human one.
    fn replace_computer_player(&mut self, slot: u8, places: u32) {
        assert!(self.loaded_computer(slot), "a file's computer player");
        assert!(self.recording.loading, "under the loading flag");
        if !self.as_saved {
            let copied = self.draw_copied_units(slot);
            assert!(places <= copied, "one place a unit");
            // Step 3: each old unit gives its place up as it is killed, and wakes with a draw.
            for _ in 0..places {
                self.random_fraction();
            }
        }
        // Steps 3 and 7: its units leave the world's list and are queued again, to be placed
        // after every other player's; step 6 before the tree's start, so the hook is a human's.
        self.computer_kinds &= !(1 << slot);
        self.replaced |= 1 << slot;
        self.computer_state.drawn[usize::from(slot)] = None;
        self.relist_player_units(slot);
        // Step 4: the seat goes to the back of each other player's list of allies (`+0x884`,
        // whose items begin at `+0x888`), which a computer ally's aid, flares and idle
        // transports walk.
        self.seat_goes_to_the_back(slot);
        // Step 8: the tree's start replays its epochs, in order, each caught up by every
        // computer player still in its slot.
        for epoch in 0..crate::techs::EPOCH_COUNT {
            let Some(tech) = self.epoch_tech(epoch) else { continue };
            if !self.researched(slot, tech) {
                continue;
            }
            for other in 1..self.players_in_use.min(self.player_count()) {
                if self.loaded_computer(other) {
                    self.loaded_catch_up_draw(other, epoch);
                }
            }
        }
        if !self.as_saved {
            self.make_seat_points(slot);
        }
        assert!(!self.loaded_computer(slot), "a human's now");
        assert!(self.computer_state.drawn[usize::from(slot)].is_none(), "no favorites");
    }

    /// The world's list for the replaced `slot`, or for player `slot` of a generated game
    /// (`World::create_generated_players`): its units leave (`DeleteQueuedUnits`
    /// 0055f947) and are placed again in the order the load restored them, each with no hint
    /// (`FlushQueuedPlacements` 0053b8ac after `CreatePlayers`' pass): before every unit of an
    /// equal key. Returns how many were placed.
    pub(crate) fn relist_player_units(&mut self, slot: u8) -> u32 {
        let mut placed = 0u32;
        for index in 0..self.unit_count {
            let owner = self.units()[crate::map::index(index)].owner;
            if owner == slot && self.unit_list.is_linked(index) {
                self.unit_list.remove(index);
            }
        }
        for index in 0..self.unit_count {
            let unit = &self.units()[crate::map::index(index)];
            if unit.owner != slot || unit.deleted || !self.takes_list_place(index) {
                continue;
            }
            let key = self.list_key(index);
            self.unit_list.place(index, key, None);
            placed += 1;
        }
        assert!(placed <= self.unit_count, "each unit once");
        assert!(self.unit_list.sorted(), "the list keeps its order");
        placed
    }

    /// The players that have an AI as the set-up and the start find them (`+0x9b4`): the
    /// file's records of the computer kind (`crate::computer_restart::players_with_ai`), less
    /// the seats a person took ([`World::replace_seated_computers`]).
    pub(crate) fn loaded_with_ai(&self, players_chunk: &[u8]) -> [bool; PLAYER_COUNT_MAX] {
        let mut with_ai = crate::computer_restart::players_with_ai(players_chunk);
        for (slot, ai) in (0u32..).zip(with_ai.iter_mut()) {
            *ai &= self.replaced >> slot & 1 == 0;
        }
        assert!(with_ai.len() == PLAYER_COUNT_MAX, "a slot a player");
        assert!((0u32..).zip(with_ai).all(|(s, ai)| !ai || self.replaced >> s & 1 == 0));
        with_ai
    }
}

/// A word with the low `count` bits set.
fn low_bits(count: usize) -> u32 {
    assert!(count <= 32, "a word's bits");
    let bits = if count >= 32 { u32::MAX } else { (1u32 << count) - 1 };
    assert_eq!(bits.count_ones() as usize, count, "that many bits");
    bits
}

#[cfg(test)]
mod tests {
    extern crate std;
    use crate::world::{PLAYER_COUNT_MAX, World};
    use std::vec::Vec;

    fn list_order(world: &World<'_>) -> Vec<u32> {
        let mut order = Vec::new();
        world.unit_list.order(&mut |slot| order.push(slot));
        order
    }

    /// Computer players 1 and 3 of a file in use, a person on seat 1 and seat 2 a human's
    /// (`ReplaceComputerPlayerWithHuman_0052da13`): seat 1 becomes a human player with no
    /// favorites; its tree's replay of epochs 0 and 1 catches computer 3 up once each, the
    /// shipped bounds' draw, after a bob phase for each of the seat's two units, and nobody else (seat 2 is human, seat 1 itself no longer a
    /// computer); its units leave the world's list and come back in load order before every
    /// unit of their column, so the start's active list visits them after player 2's there. A
    /// seat whose player is human is left alone.
    #[test]
    fn a_seated_computer_becomes_a_human_after_the_others() {
        let mut fixture = crate::world::tests::Fixture::sized(8);
        fixture.players = 4;
        fixture.classes[1].unit_class = 5;
        let epoch = |id| crate::techs::Tech { id, ..crate::techs::Tech::default() };
        fixture.techs.splice(0..0, (0..2).map(epoch));
        let mut world = fixture.world(7);
        world.seat_people(1 << 1 | 1 << 2 | 1);
        assert_eq!(world.seated, 1 << 1 | 1 << 2, "the world's slot is nobody's");
        world.set_computer_kinds(1 << 1 | 1 << 3);
        world.set_players_in_use(4);
        let a = world.spawn(1, 1, 5.5, 2.5, None).unwrap();
        let b = world.spawn(2, 1, 5.5, 4.5, None).unwrap();
        let c = world.spawn(1, 1, 5.5, 6.5, None).unwrap();
        let d = world.spawn(3, 1, 3.5, 4.5, None).unwrap();
        let [a, b, c, d] = [a, b, c, d].map(|id| world.index_of(id).unwrap());
        assert_eq!(list_order(&world), [d, c, b, a], "by column, the last placed first");
        world.recording.loading = true;
        for player in 1..4 {
            world.start_epochs(player, 1, 13);
        }
        assert!(world.computer_state.drawn[1].is_some(), "computer 1's favorites");
        let mut replay = rts_engine::random::Random::with_state(world.random_state());
        assert_eq!(
            world.replace_seated_computers(&[0; PLAYER_COUNT_MAX]),
            1 << 1,
            "only computer 1"
        );
        world.recording.loading = false;
        for _unit in 0..2 {
            replay.fraction();
        }
        for _ in 0..2 {
            replay.integer_stored(60_000, 720_000);
        }
        assert_eq!(world.random_state(), replay.state(), "computer 3 caught up an epoch each");
        assert_eq!(world.computer_slots(), 1 << 3, "seat 1 is a human's");
        assert_eq!(world.replaced_seats(), 1 << 1);
        assert!(world.computer_state.drawn[1].is_none(), "a human keeps no favorites");
        assert_eq!(world.seated, 0, "taken once");
        assert_eq!(list_order(&world), [d, c, a, b], "seat 1's units before player 2's");
        let with_ai = world.loaded_with_ai(&[]);
        assert!(with_ai.iter().all(|ai| !ai), "a chunk that does not read has none");
        world.order_start_list();
        world.step();
        let active = world.active_units().collect::<Vec<_>>();
        assert_eq!(active, [b, a, c, d], "the list's order, back to front");
        assert_eq!(
            world.replace_seated_computers(&[0; PLAYER_COUNT_MAX]),
            0,
            "nothing seated any more"
        );
    }

    /// The seat's units are killed after they are copied, and one that held a place on a
    /// resource draws once more as it gives it up; another player's places are its own. The
    /// file `liveprep-two` has one such citizen, and NeoEE drew once for it (2026-12-22).
    #[test]
    fn a_seat_s_worker_draws_as_it_gives_its_place_up() {
        let mut fixture = crate::world::tests::Fixture::sized(8);
        fixture.players = 3;
        let mut world = fixture.world(7);
        world.seat_people(1 << 1);
        world.set_computer_kinds(1 << 1);
        world.set_players_in_use(3);
        world.spawn(1, 1, 5.5, 2.5, None).unwrap();
        world.spawn(1, 1, 5.5, 4.5, None).unwrap();
        world.recording.loading = true;
        let mut replay = rts_engine::random::Random::with_state(world.random_state());
        let mut places = [0; PLAYER_COUNT_MAX];
        (places[1], places[2]) = (1, 5);
        assert_eq!(world.replace_seated_computers(&places), 1 << 1);
        world.recording.loading = false;
        for _ in 0..2 + 1 {
            replay.fraction();
        }
        assert_eq!(world.random_state(), replay.state(), "two copies and one place");
    }

    /// The path points of a seat's town: the computer player's pass makes one on each of the two
    /// vertices, which the copy leaves where they are, and the person's own pass makes two more,
    /// three draws each, after a bob phase for each building copied. So the original's dump after
    /// tick 0 had six points where the file's town has three vertices, and its draws before that
    /// tick were 21 for the seat's 21 units, then 9 for the new points (`cargo oracle replay
    /// --draws`, 2026-12-22). The strays keep to themselves: the town's group is the new points.
    #[allow(clippy::large_stack_arrays, reason = "one town's points, on the way")]
    #[test]
    fn a_seat_s_town_has_its_points_twice() {
        let mut fixture = crate::world::tests::Fixture::sized(32);
        let point = usize::from(crate::start::PATH_POINT);
        fixture.classes.resize(point + 1, crate::classes::Class::default());
        fixture.classes[point].present = true;
        fixture.classes[point].hit_points = 1;
        fixture.classes[4].unit_class = 2;
        let mut world = fixture.world(1);
        world.seat_people(1 << 1);
        world.set_computer_kinds(1 << 1);
        world.set_players_in_use(3);
        world.spawn(1, 4, 29.5, 29.5, None).unwrap();
        world.spawn(1, 4, 33.5, 29.5, None).unwrap();
        world.recording.loading = true;
        world.build_towns_after_load();
        world.refresh_loaded_town_groups();
        assert_eq!(world.town_points().len(), 2, "the computer player's");
        let mut replay = rts_engine::random::Random::with_state(world.random_state());
        assert_eq!(world.replace_seated_computers(&[0; PLAYER_COUNT_MAX]), 1 << 1);
        world.recording.loading = false;
        for _ in 0..2 + 2 * 3 {
            replay.fraction();
        }
        assert_eq!(world.random_state(), replay.state(), "two copies, two points made");
        let strays: Vec<bool> = world.town_points().iter().map(|p| p.stray).collect();
        assert_eq!(strays, [true, true, false, false]);
        let tiles: Vec<_> = world.town_points().iter().map(|p| p.tile).collect();
        assert_eq!(tiles[..2], tiles[2..], "on the same vertices");
        for at in 0..4u32 {
            world.patrols.town.points[at as usize].id = at + 1;
        }
        let town = world.town_list(1).towns()[0].id;
        let mut points = [crate::patrol::Point::FREE; crate::town_list::VERTICES_MAX];
        let group = world.town_group_now(1, town, &mut points).expect("the town's");
        assert_eq!(group.count, 2);
        assert_eq!([points[0].id, points[1].id], [3, 4], "the points the person's town made");
    }

    /// A building in a ring of walls: walls join no computer player's town, so the computer
    /// player's own pass finds one tile and makes no point, and the person's, whose town the
    /// walls join, one on each corner. The person's town is the one the load built.
    #[test]
    fn a_walled_seat_s_points_are_the_person_s_alone() {
        let mut fixture = crate::world::tests::Fixture::sized(64);
        fixture.players = 3;
        fixture.classes[4].unit_class = 2;
        let wall = fixture.classes[4];
        let walls = u16::try_from(fixture.classes.len()).unwrap();
        fixture.classes.push(wall);
        fixture.sets = std::vec![[0u64; crate::effects::SET_WORDS]; 10];
        fixture.sets[9][0] = 1 << walls;
        let point = usize::from(crate::start::PATH_POINT);
        fixture.classes.resize(point + 1, crate::classes::Class::default());
        fixture.classes[point].present = true;
        fixture.classes[point].hit_points = 1;
        let mut world = fixture.world(1);
        world.seat_people(1 << 1);
        world.set_computer_kinds(1 << 1);
        world.set_players_in_use(3);
        world.spawn(1, 4, 40.5, 40.5, None).unwrap();
        for (x, y) in [(36.5, 36.5), (44.5, 36.5), (44.5, 44.5), (36.5, 44.5)] {
            world.spawn(1, walls, x, y, None).unwrap();
        }
        world.recording.loading = true;
        world.build_towns_after_load();
        let town = world.town_list(1).towns()[0];
        assert_eq!((town.tiles, town.vertices), (5, 4), "the person's town has the walls");
        world.refresh_loaded_town_groups();
        assert!(world.town_points().is_empty(), "none by the computer player");
        assert_eq!(world.town_list(1).towns()[0], town, "the person's town as it was");
        assert_eq!(world.replace_seated_computers(&[0; PLAYER_COUNT_MAX]), 1 << 1);
        world.recording.loading = false;
        assert_eq!(world.town_points().len(), 4, "one a corner");
        assert!(world.town_points().iter().all(|p| !p.stray), "the person's");
    }

    /// Step 4 of 0052da13: the seated slot 2, allied with 1 and 3 from the start, goes to
    /// the back of each other player's list of allies, its own list keeping the old order.
    #[test]
    fn a_seat_goes_to_the_back_of_its_allies_lists() {
        let mut fixture = crate::world::tests::Fixture::sized(8);
        fixture.players = 4;
        let mut world = fixture.world(7);
        for a in 1..4u8 {
            for b in 1..4u8 {
                if a != b {
                    world.set_war(a, b, false);
                }
            }
        }
        world.seat_people(1 << 2);
        world.set_computer_kinds(1 << 2 | 1 << 3);
        world.set_players_in_use(4);
        world.recording.loading = true;
        assert_eq!(world.replace_seated_computers(&[0; PLAYER_COUNT_MAX]), 1 << 2, "the seat");
        world.recording.loading = false;
        let list = |world: &World<'_>, player: u8| {
            let mut out = [0u8; PLAYER_COUNT_MAX];
            let count = world.allies_of(player, &mut out);
            out[..count].to_vec()
        };
        assert_eq!(list(&world, 1), [3, 2], "the seat last");
        assert_eq!(list(&world, 3), [1, 2], "the seat last");
        assert_eq!(list(&world, 2), [1, 3], "its own list as it was");
    }
}
