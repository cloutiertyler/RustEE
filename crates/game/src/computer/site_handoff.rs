//! A builder lost to its site (`FUN_0046569c`, read in the decompilation and the disassembly of
//! the user's `Empire Earth.exe`; `notes/computer_players.md` 3.3.17).
//!
//! When a computer player's unit manager forgets a citizen or a fishing boat (unit classes 6
//! and 0x16, `RequeueDeadUnit` 00490866 after the unit leaves its record), from its player's
//! `OnUnitKilled` (slot 49, the first thing `EEComplexUnit::Kill` 005ed43f does, so before the
//! goals are cleared), the build manager looks at the unit's current goal (`+0x1ec`). A build
//! goal (`EEUGBuildRepair`) whose target is a foundation not yet begun (unit slot 22) is handed
//! on:
//!
//! - to the free citizen nearest the site's tile on its land (`FindNearestCitizen` 0048f41c,
//!   [`Computers::nearest_builder`]), as a new build goal on the site (`FUN_0060bad0` with the
//!   builder's player and 0). When the builder is gathering (goal kind 6) and the site is not a
//!   Farm (0x2a), the gathering waits behind it (`PushUnitGoal_005f05bd` with 1); otherwise its
//!   goals are cleared (`ClearGoalQueue_005e9664`) and the goal pushed alone. Then it enters
//!   MoveToRepairSite (0x1f51, `SetAction` and class slot 29);
//! - or, with no such citizen, the goal's class (`+0x4c`) goes back to the front of its epoch's
//!   queue with the site's tile (`FUN_00468ba7` on `this + 4 + 20 × epoch`, the epoch from the
//!   class's tech as `QueueBuilding` files it). The site stays, and no demand is added.
//!
//! Nothing asks whether the site still stands: one taken away as another of its builders died
//! (`computer::abandoned`) is a foundation not begun until the tick's deletions, so when a
//! calamity kills several builders at once the last of them files the tile again (seen in
//! NeoEE: oracle seed 40006, tick 6484).
//!
//! The port asks the nearest citizen through the computer players' kit
//! (`computer::kill_answer`), which a ticking world always holds.
//!
//! The original hands the site on inside the kill wherever it happens, the think included: a
//! stuck builder the path manager's sweep handed its player dies at the end of that player's
//! think (`computer::swept`, 0043fb00), and its `Kill` reaches this hook with the build manager
//! the think is using. The port holds a thinking player's state apart from the world, so there
//! the search for a citizen and the build goal run as usual (they read and change only the
//! world), and a class to file again waits in the world's mailbox (`State::refiled`) for the
//! held state, which takes it right after the kill ([`take_refiled`]: each kill of
//! the units handed over and let go, `Computers::kill_swept`, and once more before the state goes
//! back). Orders the think gives take sites away too, so it also catches up with the mailbox
//! ([`catch_up`]) before it queues a building and between its steps, and the queue it goes on
//! with is the original's.

use super::build::{FARM, class_epoch};
use super::{Computer, Request};
use crate::behavior::Target;
use crate::units::{CITIZEN_CLASS, FISHING_BOAT_CLASS, Unit};
use crate::world::World;

impl World<'_> {
    /// `FUN_0046569c` for `dying`, a computer player's unit its unit manager has just forgotten
    /// (see the module's notes).
    pub(crate) fn hand_over_site(&mut self, dying: &Unit) {
        let unit_class = self.class_of(dying).unit_class;
        if unit_class != CITIZEN_CLASS && unit_class != FISHING_BOAT_CLASS {
            return;
        }
        let owner = dying.owner;
        if self.computer_state.players[usize::from(owner)].is_none() {
            return;
        }
        let Target::Build { site, class, .. } = dying.order_goal().target else { return };
        let Some(found) = self.unit(site).copied() else { return };
        // ORIGINAL BUG: a site taken away this tick is filed again.
        if found.deleted || !crate::sight::waiting_to_begin(&found) {
            return;
        }
        let Some(kit) = self.answer_kit else { return };
        let tile = self.anchor(&found);
        let (Ok(x), Ok(y)) = (u16::try_from(tile.0), u16::try_from(tile.1)) else { return };
        let builder = kit.computers().nearest_builder(self, owner, ((x, y), found.class));
        match builder {
            Some(builder) => self.give_site(builder, &found),
            None => self.file_site_again(owner, class, (x, y)),
        }
        assert!(found.foundation, "only a foundation is handed on");
        assert!(owner != 0, "the world keeps no computer player");
    }

    /// The found branch: `builder` takes a build goal on `site` and makes for it.
    fn give_site(&mut self, builder: u32, site: &Unit) {
        let index = self.index_of(builder).expect("a free citizen stands");
        if self.strands_later(builder) {
            // It dies before it takes a step, so the goal alone matters: its death reads it.
            let target = self.build_target(site.id);
            let body = self.unit_mut(index);
            body.chain = crate::routes::Chain::default();
            body.goal = crate::behavior::Goal { target, player: false, attempts: 0 };
            return;
        }
        let order = self.units()[crate::map::index(index)].order_goal();
        let gathering = matches!(order.target, Target::Gather { .. });
        let keep = gathering && site.class != FARM;
        if !keep {
            self.clear_goals(index);
        }
        let given = self.give_build_goal(index, site.id, (keep, false));
        let unit = self.units()[crate::map::index(index)];
        assert!(!given || !keep || !unit.queued.is_empty(), "the gathering waits behind");
        assert!(site.id != builder, "a citizen and its site");
    }

    /// The branch with no builder: `class` back at the front of its queue with `spot`; for the
    /// thinking player, into the mailbox its held state empties.
    fn file_site_again(&mut self, owner: u8, class: u16, spot: (u16, u16)) {
        self.file_lost(Lost { owner, class, spot: Some(spot), last: false });
        assert!(owner != 0, "the world keeps no computer player");
    }

    /// `QueueBuilding(class, 1, 0)` for `owner`, whose site of `class` was taken away
    /// (`computer::abandoned`).
    pub(super) fn file_class_again(&mut self, owner: u8, class: u16) {
        self.file_lost(Lost { owner, class, spot: None, last: true });
        assert!(owner != 0, "the world keeps no computer player");
    }

    /// The wall manager's loss hook (`QueueRebuildOfLostBuilding_00499c79`) asks for `owner`'s
    /// lost wall piece of `class` again, at the back with its tile. A recovered build's piece
    /// (`RecoverFailedBuilds` 00465c9f) dies in its player's own think, so it too goes by the
    /// mailbox then.
    pub(super) fn file_piece_again(&mut self, owner: u8, class: u16, spot: (u16, u16)) {
        self.file_lost(Lost { owner, class, spot: Some(spot), last: true });
        assert!(owner != 0, "the world keeps no computer player");
    }

    /// Files `lost` with its player's state, or in the mailbox while that state is out
    /// thinking. The game stops when the mailbox is full.
    fn file_lost(&mut self, lost: Lost) {
        let at = usize::from(lost.owner);
        if self.thinking && self.computer_state.cursor == lost.owner {
            self.computer_state.refiled.post(lost);
            assert!(!self.computer_state.refiled.is_empty(), "posted");
            return;
        }
        let Some(mut computer) = self.computer_state.players[at] else { return };
        refile(&mut computer, self, lost);
        self.computer_state.players[at] = Some(computer);
        assert_eq!(computer.player, lost.owner, "its own slot");
    }
}

/// The mailbox's room. Each kill of the sweep's files at most two sites (the loss hook's, then
/// the site taken away, `computer::abandoned`) before it is emptied; the orders of a whole think
/// share it. The original files each at once, so past this the game stops.
pub(super) const REFILED_MAX: usize = 250;

/// A lost site to file again: its player and class, and its tile when it goes to the front of
/// the queue; with none it goes to the back as any building asked for does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Lost {
    owner: u8,
    class: u16,
    spot: Option<(u16, u16)>,
    /// To the back of the queue, not its front.
    last: bool,
}

/// A lost site waiting in the mailbox.
type Refiled = Option<Lost>;

/// The sites that wait, in the order they were lost, with nothing past the last.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Mailbox([Refiled; REFILED_MAX]);

const _: () = assert!(REFILED_MAX <= u8::MAX as usize, "a count in a byte");

impl Default for Mailbox {
    fn default() -> Mailbox {
        Mailbox([None; REFILED_MAX])
    }
}

impl Mailbox {
    /// Puts `lost` after the others. The game stops when the mailbox is full.
    fn post(&mut self, lost: Lost) {
        let held = self.0.iter().take_while(|r| r.is_some()).count();
        self.0[crate::room::place("sites lost in a think", held, REFILED_MAX)] = Some(lost);
        assert_eq!(self.get(held), Some(lost), "posted");
    }

    /// The site at place `at`, if there is one.
    fn get(&self, at: usize) -> Refiled {
        self.0.get(at).copied().flatten()
    }

    /// Empties it; returns how many it held.
    fn empty(&mut self) -> usize {
        let held = self.0.iter().take_while(|r| r.is_some()).count();
        self.0[..held].fill(None);
        assert!(self.is_empty(), "the mailbox empty");
        held
    }

    /// Whether none waits.
    pub(crate) fn is_empty(&self) -> bool {
        self.0.iter().all(Option::is_none)
    }
}

/// `FUN_00468ba7` for a lost site: its class at the front of `computer`'s queue with its spot,
/// unless its epoch is unknown or the queue is full; `QueueBuilding` (forced, at the back) for
/// one with no spot, `QueueBuildingAt` (00468189) for a wall piece lost.
fn refile(computer: &mut Computer, world: &World<'_>, lost: Lost) {
    assert!(computer.player == lost.owner, "its own");
    let Lost { class, spot, last, .. } = lost;
    let Some(spot) = spot else {
        let _ = super::Computers::file_building(computer, world, class, (true, false));
        return;
    };
    if last {
        let _ = super::Computers::file_building_at(computer, world, class, spot);
        return;
    }
    if class_epoch(world, class).is_none() {
        return;
    }
    computer.file(0, Request { class, count: 1, building: true, spot, list: 0 });
    assert!(usize::from(computer.request_count) <= super::REQUESTS_MAX, "a bounded list");
    assert_eq!(computer.requests[0].class, class, "filed at the front");
}

/// Files with the thinking `computer` the sites the mailbox holds that it has not taken yet, in
/// the order they were lost. The original files each inside the kill, so whatever the think asks
/// of its queue afterwards finds it there: a Barracks filed again keeps the soldiers asked for
/// next from queueing a second one (0046802d, not forced).
pub(super) fn catch_up(computer: &mut Computer, world: &World<'_>) {
    if !world.thinking || world.computer_state.cursor != computer.player {
        return;
    }
    for at in usize::from(computer.refiled_taken)..REFILED_MAX {
        let Some(lost) = world.computer_state.refiled.get(at) else { break };
        assert_eq!(lost.owner, computer.player, "only the thinking player's wait");
        computer.refiled_taken += 1;
        refile(computer, world, lost);
    }
    let taken = usize::from(computer.refiled_taken);
    assert!(taken <= REFILED_MAX, "each once");
    assert!(world.computer_state.refiled.get(taken).is_none(), "none left");
}

/// The thinking `computer` takes the sites its builders lost meanwhile from the world's
/// mailbox, in the order they were lost, and empties it. Returns how many it held.
pub(super) fn take_refiled(computer: &mut Computer, world: &mut World<'_>) -> u32 {
    catch_up(computer, world);
    let taken = u32::from(core::mem::take(&mut computer.refiled_taken));
    let held = world.computer_state.refiled.empty();
    assert_eq!(taken as usize, held, "every one of them taken");
    taken
}

#[cfg(test)]
mod tests {
    extern crate std;
    use crate::behavior::Goal;
    use crate::computer::{ATTRIBUTE_COUNT, Attribute, Computers, Difficulty, Roster};
    use crate::world::tests::Fixture;

    const ROSTER: Roster =
        Roster { citizen: 2, town_center: 4, house: None, barracks: None, soldiers: [None; 4] };

    /// A Barracks site (class 34, tech 1034) at (20, 20) not yet begun, its builder (a citizen,
    /// unit class 6) killed, the citizens on the script. With a free citizen at (24, 20) the
    /// site is handed to it, which then is busy, so as the dead builder's goals are cleared the
    /// site goes (`computer::abandoned`); with none, the Barracks goes back to the front of the
    /// queue with the site's tile, then the site goes and the Barracks is filed again at the
    /// back, which is all that happens for a builder of another unit class. A site begun, its
    /// builder counted, hands nothing on.
    #[test]
    fn a_lost_builders_site_goes_to_the_nearest_citizen() {
        let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        for (helper, begun, unit_class) in
            [(true, false, 6), (false, false, 6), (true, true, 6), (false, false, 1)]
        {
            let mut fixture = Fixture::sized(24);
            fixture.classes.resize(40, crate::classes::Class::default());
            fixture.classes[2].unit_class = unit_class;
            fixture.classes[2].work_rate = 1.0;
            fixture.classes[34] = crate::classes::Class {
                tech_id: 1034,
                tile_size: 2,
                unit_class: 2,
                hit_points: 100,
                ..fixture.classes[4]
            };
            let tech = crate::techs::Tech { id: 1034, object: 34, ..Default::default() };
            let at = fixture.techs.partition_point(|t| t.id < 1034);
            fixture.techs.insert(at, tech);
            crate::behavior::citizens::tests::on_script(fixture, 3, |world| {
                let site = world.spawn_foundation(1, 34, (20.5, 20.5)).unwrap();
                let dying = world.spawn(1, 2, 19.5, 19.5, None).unwrap();
                let free = helper.then(|| world.spawn(1, 2, 24.5, 20.5, None).unwrap());
                let computers =
                    Computers::new(world, 1 << 1, &attributes, ROSTER, Difficulty::Medium);
                computers.start(world);
                let at = world.index_of(dying).unwrap();
                let mut target = world.build_target(site);
                if let crate::behavior::Target::Build { work, .. } = &mut target {
                    work.counted = begun;
                }
                world.unit_mut(at).goal = Goal { target, player: false, attempts: 0 };
                // A builder still on its auto waypoints is as much its site's (`+0x1ec`).
                crate::routes::put_behind_waypoint(world.unit_mut(at), (19, 20));
                if begun {
                    let site_at = world.index_of(site).unwrap();
                    world.unit_mut(site_at).begun = true;
                }
                world.unit_mut(at).hit_points = 0;
                world.kill(at);
                let computer = computers.computer(world, 1);
                let handed = free.map(|f| *world.unit(f).unwrap());
                // Sent: a build goal on the site, or the site first in its build queue.
                let ordered = handed.is_some_and(|u| {
                    let goal = u.order_goal().target;
                    matches!(goal, crate::behavior::Target::Build { site: s, .. } if s == site)
                        || (u.build_count > 0 && u.builds[0] == site)
                });
                let stands = world.unit(site).is_some_and(|s| s.alive);
                let filed = &computer.requests[..usize::from(computer.request_count)];
                assert!(filed.iter().all(|r| r.class == 34 && r.building), "Barracks");
                match (helper, begun) {
                    (_, true) => {
                        assert!(!ordered && stands, "nothing handed on");
                        assert!(filed.is_empty(), "nothing filed");
                    }
                    // The loss hook sends the free citizen; then the dead builder's goals
                    // are cleared, the site has no builder counted yet and no free citizen is
                    // left, so it goes (`computer::abandoned`, `Kill` 005ed43f).
                    (true, false) => assert!(ordered && !stands, "sent, and then the site goes"),
                    (false, false) => {
                        assert!(!stands, "the site goes");
                        let last = filed.last().expect("filed again");
                        assert_eq!(last.spot, (0, 0), "by its clearing, with no tile");
                        assert_eq!(filed.len(), if unit_class == 6 { 2 } else { 1 });
                        let hooked = filed.len() == 1 || filed[0].spot == (20, 20);
                        assert!(hooked, "the hook's at the front, with the site's tile");
                    }
                }
            });
        }
    }

    /// The same Barracks site not yet begun, its builder stranded by the load, which dies before
    /// its player has a seat (`World::settle_stranded`). With another citizen the site is handed
    /// on; with none the Barracks is filed again at the front with its tile, the site goes, and it
    /// is filed once more at the back. A player that is not active hears of no loss, but its
    /// builder's goals are emptied all the same, so the site goes and is filed at the back alone.
    /// With a nearer citizen stranded after it, the site goes to that one first (0046569c asks who
    /// lives), the builder's emptied goals then send the other citizen, and the nearer one's death
    /// finds nobody free: filed at the front and, the site taken away, at the back.
    #[test]
    fn a_stranded_builders_site_is_handed_on() {
        let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        let cases =
            [(true, true, false), (false, true, false), (false, false, false), (true, true, true)];
        for (helper, active, nearer) in cases {
            let mut fixture = Fixture::sized(24);
            fixture.classes.resize(40, crate::classes::Class::default());
            fixture.classes[2].unit_class = 6;
            fixture.classes[2].work_rate = 1.0;
            fixture.classes[34] = crate::classes::Class {
                tech_id: 1034,
                tile_size: 2,
                unit_class: 2,
                hit_points: 100,
                ..fixture.classes[4]
            };
            let tech = crate::techs::Tech { id: 1034, object: 34, ..Default::default() };
            let at = fixture.techs.partition_point(|t| t.id < 1034);
            fixture.techs.insert(at, tech);
            crate::behavior::citizens::tests::on_script(fixture, 3, |world| {
                let site = world.spawn_foundation(1, 34, (20.5, 20.5)).unwrap();
                let dying = world.spawn(1, 2, 19.5, 19.5, None).unwrap();
                let free = helper.then(|| world.spawn(1, 2, 24.5, 20.5, None).unwrap());
                let at = world.index_of(dying).unwrap();
                let target = world.build_target(site);
                world.unit_mut(at).goal = Goal { target, player: false, attempts: 0 };
                let second = nearer.then(|| world.spawn(1, 2, 19.5, 20.5, None).unwrap());
                assert!(world.strand_loaded(dying, true), "it dies");
                assert!(second.is_none_or(|id| world.strand_loaded(id, true)), "so does it");
                assert!(world.unit(site).unwrap().alive, "nobody to answer yet");
                let computers =
                    Computers::new(world, 1 << 1, &attributes, ROSTER, Difficulty::Medium);
                world.set_ai_toggle(1, crate::world::AI_ACTIVE, active);
                computers.start(world);
                let computer = computers.computer(world, 1);
                let filed = &computer.requests[..usize::from(computer.request_count)];
                let spots: std::vec::Vec<_> = filed.iter().map(|r| r.spot).collect();
                if nearer {
                    assert_eq!(spots, [(20, 20), (0, 0)], "by the second death");
                    assert!(!world.unit(site).is_some_and(|s| s.alive), "the site goes");
                } else if let Some(free) = free {
                    let unit = *world.unit(free).unwrap();
                    let sent = matches!(unit.order_goal().target,
                        crate::behavior::Target::Build { site: s, .. } if s == site);
                    assert!(sent || unit.builds[0] == site, "the other citizen's now");
                } else {
                    let tile = if active { &[(20, 20), (0, 0)][..] } else { &[(0, 0)] };
                    assert_eq!(spots, tile, "filed again, active: {active}");
                    assert!(!world.unit(site).is_some_and(|s| s.alive), "the site goes");
                }
                let after = computers.computer(world, 1).request_count;
                computers.start(world);
                assert_eq!(computers.computer(world, 1).request_count, after, "once");
            });
        }
    }

    /// The same Barracks site, its builder killed by the sweep at the end of its own player's
    /// think (`kill_swept`, 0043fb00) with no free citizen: the class goes back to the front of
    /// the state the think holds, at once, and the world's copy of that state is not touched,
    /// the mailbox left empty.
    #[test]
    fn a_builder_lost_while_its_player_thinks_files_into_the_held_state() {
        let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        let mut fixture = Fixture::sized(24);
        fixture.classes.resize(40, crate::classes::Class::default());
        fixture.classes[2].unit_class = 6;
        fixture.classes[34] = crate::classes::Class {
            tech_id: 1034,
            tile_size: 2,
            unit_class: 2,
            hit_points: 100,
            ..fixture.classes[4]
        };
        let tech = crate::techs::Tech { id: 1034, object: 34, ..Default::default() };
        let at = fixture.techs.partition_point(|t| t.id < 1034);
        fixture.techs.insert(at, tech);
        let mut world = fixture.world(3);
        let site = world.spawn_foundation(1, 34, (20.5, 20.5)).unwrap();
        let dying = world.spawn(1, 2, 19.5, 19.5, None).unwrap();
        let computers = Computers::new(&world, 1 << 1, &attributes, ROSTER, Difficulty::Medium);
        computers.start(&mut world);
        let at = world.index_of(dying).unwrap();
        let target = world.build_target(site);
        world.unit_mut(at).goal = Goal { target, player: false, attempts: 0 };
        let mut held = computers.computer(&world, 1);
        world.swept.push(1, dying);
        (world.thinking, world.computer_state.cursor) = (true, 1);
        assert_eq!(Computers::kill_swept(&mut held, &mut world), 1, "the builder dies");
        world.thinking = false;
        // The hook's at the front, then the site taken away's at the back.
        assert_eq!(held.request_count, 2, "filed in the held state");
        assert_eq!((held.requests[1].class, held.requests[1].spot), (34, (0, 0)));
        let filed = held.requests[0];
        assert_eq!((filed.class, filed.building, filed.spot), (34, true, (20, 20)));
        assert_eq!(computers.computer(&world, 1).request_count, 0, "the copy untouched");
        assert!(world.computer_state.refiled.is_empty(), "the mailbox empty");
        assert!(world.unit(site).is_none_or(|s| !s.alive), "the site goes");
    }

    /// A Barracks site taken away in its own player's think is in the queue by the time the
    /// think asks for a Barracks to make soldiers in, so that one is not queued as well, as the
    /// original files it inside the kill (seen in NeoEE: one Barracks waited where the port had
    /// two). The mailbox, emptied afterwards, gives it only once, and forced it is queued again.
    #[test]
    fn a_site_lost_in_a_think_is_queued_before_the_next_asked_for() {
        let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        let mut fixture = Fixture::sized(24);
        fixture.classes.resize(40, crate::classes::Class::default());
        fixture.classes[34] = crate::classes::Class { tech_id: 1034, ..fixture.classes[4] };
        let tech = crate::techs::Tech { id: 1034, object: 34, ..Default::default() };
        let at = fixture.techs.partition_point(|t| t.id < 1034);
        fixture.techs.insert(at, tech);
        let mut world = fixture.world(3);
        let computers = Computers::new(&world, 1 << 1, &attributes, ROSTER, Difficulty::Medium);
        computers.start(&mut world);
        let mut held = computers.computer(&world, 1);
        let before = held.request_count;
        (world.thinking, world.computer_state.cursor) = (true, 1);
        world.file_class_again(1, 34);
        assert_eq!(held.request_count, before, "in the mailbox");
        assert!(!Computers::queue_building(&mut held, &world, 34, (false, false)), "queued");
        assert_eq!(held.request_count, before + 1, "the site's alone");
        assert_eq!(super::take_refiled(&mut held, &mut world), 1, "the one lost");
        assert_eq!((held.request_count, held.refiled_taken), (before + 1, 0), "taken once");
        assert!(world.computer_state.refiled.is_empty(), "emptied");
        assert!(Computers::queue_building(&mut held, &world, 34, (true, false)), "forced");
        assert_eq!(held.request_count, before + 2, "one more");
    }

    /// Two builders of the same Barracks site killed in one tick, as a calamity kills them,
    /// nobody free: the first death files the tile and takes the site away, the second files
    /// the tile once more, the site being gone only at the tick's end, and the class is filed
    /// once behind. After the deletions a third builder's death files nothing.
    #[test]
    fn a_site_taken_away_is_filed_again_until_it_is_deleted() {
        let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        let mut fixture = Fixture::sized(24);
        fixture.classes.resize(40, crate::classes::Class::default());
        fixture.classes[2].unit_class = 6;
        fixture.classes[34] = crate::classes::Class {
            tech_id: 1034,
            tile_size: 2,
            unit_class: 2,
            hit_points: 100,
            ..fixture.classes[4]
        };
        let tech = crate::techs::Tech { id: 1034, object: 34, ..Default::default() };
        let at = fixture.techs.partition_point(|t| t.id < 1034);
        fixture.techs.insert(at, tech);
        crate::behavior::citizens::tests::on_script(fixture, 3, |world| {
            let site = world.spawn_foundation(1, 34, (21.0, 21.0)).unwrap();
            let builders = [18.5, 19.5, 17.5].map(|x| world.spawn(1, 2, x, 18.5, None).unwrap());
            let computers = Computers::new(world, 1 << 1, &attributes, ROSTER, Difficulty::Medium);
            computers.start(world);
            let target = world.build_target(site);
            for builder in builders {
                let at = world.index_of(builder).unwrap();
                world.unit_mut(at).goal = Goal { target, player: false, attempts: 0 };
            }
            let fall = |world: &mut crate::world::World<'_>, builder: u32| {
                let at = world.index_of(builder).unwrap();
                world.unit_mut(at).hit_points = 0;
                world.kill(at);
                let computer = computers.computer(world, 1);
                let count = usize::from(computer.request_count);
                computer.requests[..count].iter().map(|r| r.spot).collect::<std::vec::Vec<_>>()
            };
            let (tile, none) = ((20, 20), (0, 0));
            assert_eq!(fall(world, builders[0]), [tile, none], "the site goes");
            assert!(world.unit(site).is_some_and(|s| !s.alive && !s.deleted), "not deleted yet");
            assert_eq!(fall(world, builders[1]), [tile, tile, none], "its tile filed again");
            world.delete_queued();
            assert_eq!(fall(world, builders[2]), [tile, tile, none], "deleted, it is nobody's");
        });
    }
}
