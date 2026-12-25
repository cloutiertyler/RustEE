//! A death answered inside its `Kill` (`notes/computer_players.md` 5.3.1).
//!
//! In the original a unit's `Kill` calls its player's `OnUnitKilled` (0055c397), which for a
//! computer player runs its managers' hooks there and then (`EEComputerPlayer::OnUnitKilled`
//! 0043f736 → `CombatHookOnUnitAttacked_00471f8e` → `RecordAttackOnUnit_0046fd28`), so when the
//! citizen's bucket passes 20 the combat manager answers (`RespondToAttack` 0047111d, with its
//! hostile-player draw and the groups it sends or makes) before the rest of the `Kill`, and
//! before anything later in the same unit's or shot's turn draws.
//!
//! The port's computer players live outside the world (`Computers`, with the borrowed attribute
//! table and nations), and the world reaches them only through the hook its step is given. So
//! the computer players lend the world a [`Kit`]: a copy of everything their answer reads that
//! the world does not hold (the attribute table, the roster, the targeting rows, the game's
//! difficulty and options). [`World::answer_inside_kill`] builds a [`Computers`] from it and
//! runs the answers noted, from the kill itself, as the original does.
//!
//! The kit is refreshed by every step of the computer players (`Computers::start`); a world
//! loaded from a save has none until the first step lends it ([`World::step_with`] asks its
//! hook to lend at the start of the first tick after a load, `crate::participants`). A death in the
//! trigger pass, which runs after the computer players have stepped and put their state back,
//! is answered inside its `Kill` too. While a computer player thinks (`World::thinking`), a
//! death's answer waits for the hook's end (`World::answer_now`) **[port stand-in: the original
//! answers inside it too; the thinking player's state is held apart from the world]**.

use super::{ATTRIBUTE_COUNT, Attribute, Computers, Difficulty, Roster, targeting, variables};
use crate::participants::Asked;
use crate::world::{PLAYER_COUNT_MAX, World};

/// What a [`Computers`] lends the world to answer a death inside its `Kill`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Kit {
    base: [Attribute; ATTRIBUTE_COUNT],
    mask: u32,
    roster: Roster,
    targeting: [targeting::Row; targeting::ROWS],
    base_difficulty: Difficulty,
    deathmatch: bool,
    unlimited: bool,
    map_characteristics: u32,
    interval_ms: u32,
}

impl Computers<'_> {
    /// The kit these computer players lend the world (`World::answer_kit`).
    pub(crate) fn kit(&self) -> Kit {
        assert!(self.interval_ms > 0, "a scheduler");
        assert!(self.mask & 1 == 0, "the world is no computer player");
        Kit {
            base: *self.base,
            mask: self.mask,
            roster: self.roster,
            targeting: self.targeting,
            base_difficulty: self.base_difficulty,
            deathmatch: self.deathmatch,
            unlimited: self.unlimited,
            map_characteristics: self.map_characteristics,
            interval_ms: self.interval_ms,
        }
    }

    /// Lends the world this kit (`World::answer_kit`), in place of any it held.
    pub(crate) fn lend(&self, world: &mut World<'_>) {
        world.answer_kit = Some(self.kit());
        assert!(world.computer_state.started, "lent once the players start");
    }
}

impl Kit {
    /// Computer players that answer as the lender would: the same tables and options, their
    /// per-player attributes loaded afresh (`Computers::load_player`), no nations (a nation is
    /// picked only at the first think, never in an answer) and no starting state (the world
    /// already holds it: a kit is lent only once the players have started).
    pub(super) fn computers(&self) -> Computers<'_> {
        assert!(self.interval_ms > 0, "a scheduler");
        assert!(self.mask & 1 == 0, "the world is no computer player");
        Computers {
            bases: [None; PLAYER_COUNT_MAX],
            mask: self.mask,
            attributes: self.base,
            base: &self.base,
            direct: variables::Direct::default(),
            overridden: false,
            roster: self.roster,
            targeting: self.targeting,
            difficulty: self.base_difficulty,
            base_difficulty: self.base_difficulty,
            deathmatch: self.deathmatch,
            unlimited: self.unlimited,
            map_characteristics: self.map_characteristics,
            nations: None,
            interval_ms: self.interval_ms,
        }
    }
}

impl World<'_> {
    /// Runs the answers a death just noted, inside its `Kill` (`OnUnitKilled` 0043f736 →
    /// 00471f8e → `RecordAttackOnUnit_0046fd28` → `RespondToAttack` 0047111d), when the world
    /// is stepping, holds a kit and no computer player is thinking. Returns how many ran.
    pub(crate) fn answer_inside_kill(&mut self) -> u32 {
        let asked = self.asked != Asked::Pass;
        if !self.combat.hits.waiting() || !self.added.ticking || asked || self.thinking {
            return 0;
        }
        let Some(kit) = self.answer_kit else { return 0 };
        assert!(self.computer_state.started, "a kit is lent once the players start");
        let tick = self.tick();
        self.asked = Asked::Answers;
        let answered = kit.computers().take_attack_answers(self);
        self.asked = Asked::Pass;
        assert!(!self.combat.hits.waiting(), "every answer ran");
        assert_eq!(self.tick(), tick, "answering does not step");
        answered
    }
}

#[cfg(test)]
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    reason = "small seeded test values"
)]
mod tests {
    extern crate std;
    use crate::computer::groups::{self, Mission};
    use crate::computer::intelligence::LAND;
    use crate::computer::respond::RESPOND_ABOVE;
    use crate::computer::{ATTRIBUTE_COUNT, Attribute, Computers, Difficulty, Roster};
    use crate::participants::Asked;
    use crate::world::World;
    use crate::world::tests::Fixture;

    /// Player 1, a computer player at war with player 2, with a defence of three soldiers and
    /// two idle ones, and its citizens (unit class 6) to lose in one cell; its computer players
    /// started, which lends the world their kit.
    fn game<'f, 't>(
        fixture: &'f mut Fixture,
        attributes: &'t [Attribute; ATTRIBUTE_COUNT],
    ) -> (World<'f>, Computers<'t>) {
        fixture.players = 3;
        fixture.classes[2].unit_class = 6;
        // A fighter the selector can pick (a unit kind, its tech available).
        (fixture.classes[1].tech_id, fixture.classes[1].unit_kind) = (9000, 1);
        let mut world = fixture.world(7);
        world.set_war(1, 2, true);
        world.set_war(2, 1, true);
        let soldiers: [u32; 3] =
            core::array::from_fn(|at| world.spawn(1, 1, 20.5 + at as f32, 20.5, None).unwrap());
        for x in [24.5, 25.5] {
            world.spawn(1, 1, x, 22.5, None).unwrap();
        }
        let roster = Roster { citizen: 2, town_center: 4, ..Roster::default() };
        let computers = Computers::new(&world, 1 << 1, attributes, roster, Difficulty::Medium);
        computers.start(&mut world);
        // The land favorite the selector fills the group with (class 1, which the candidate
        // lists leave out as the priest's id).
        world.computer_state.players[1].as_mut().expect("a computer player").favorite = Some(1);
        let defence = (Mission::Defend, 2, (20, 20), None);
        assert_eq!(computers.form_group(&mut world, 1, defence, &soldiers), Some(0));
        (world, computers)
    }

    /// Kills 21 citizens in one cell, the last inside a step when `ticking`.
    fn lose_citizens(world: &mut World<'_>, ticking: bool) {
        for at in 0..=RESPOND_ABOVE {
            let (x, y) = (28.5 + f32::from(at % 7), 28.5 + f32::from(at / 7));
            let id = world.spawn(1, 2, x, y, None).unwrap();
            let index = world.index_of(id).unwrap();
            world.unit_mut(index).hit_points = 0;
            world.added.ticking = ticking && at == RESPOND_ABOVE;
            world.kill(index);
        }
        world.added.ticking = false;
    }

    /// The 21st death inside a step is answered inside its `Kill` with the kit the players
    /// lent at their start: nothing is left waiting, and the world comes out exactly as the
    /// lender's own answer after the kill leaves it (the same sub-group handed kind 10 at the
    /// tile, the same group made, the same draws), so the kit answers as the lender would.
    #[test]
    fn a_death_inside_a_step_is_answered_inside_its_kill() {
        let mut attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        attributes[13] = Attribute { first: 80, second: 80, third: 0.0 };
        let mut inside_fixture = Fixture::sized(32);
        let (mut inside, _lender) = game(&mut inside_fixture, &attributes);
        assert!(inside.answer_kit.is_some(), "lent at the start");
        lose_citizens(&mut inside, true);
        assert!(!inside.combat.hits.waiting(), "answered inside the kill");
        let mut after_fixture = Fixture::sized(32);
        let (mut after, mut lender) = game(&mut after_fixture, &attributes);
        lose_citizens(&mut after, false);
        assert!(after.combat.hits.waiting(), "outside a step it waits for the players");
        assert_eq!(lender.take_attack_answers(&mut after), 1, "answered by the lender");
        let land = inside.groups.sub((1, 0, LAND));
        assert_eq!((land.kind, land.mode, land.location), (groups::KIND_RESPOND, 2, (34, 30)));
        assert_eq!(inside.groups.group(1, 1).mission, Some(Mission::Attack), "a group made");
        assert_eq!(inside.groups, after.groups, "the same groups");
        assert_eq!(inside.random.state(), after.random.state(), "the same draws");
    }

    /// A trigger's order to a computer player's citizens (slot 19, 004301cd → 00471f8e) counts
    /// one hit each at their cell, as their deaths would: 20 are noted and the 21st is answered
    /// inside the order, the citizens alive. One off the map counts none, nor does a person's.
    #[test]
    fn citizens_a_trigger_orders_count_as_hits() {
        let mut attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        attributes[13] = Attribute { first: 80, second: 80, third: 0.0 };
        let mut fixture = Fixture::sized(32);
        let (mut world, _lender) = game(&mut fixture, &attributes);
        let place = |at: u16| (28.5 + f32::from(at % 7), 28.5 + f32::from(at / 7));
        let ids: std::vec::Vec<u32> = (0..=RESPOND_ABOVE)
            .map(|at| world.spawn(1, 2, place(at).0, place(at).1, None).unwrap())
            .collect();
        let person = world.spawn(2, 2, 27.5, 26.5, None).unwrap();
        world.added.ticking = true;
        world.hold_for_computer(person);
        assert!(world.combat.hits.cells(2).is_empty(), "a person's");
        let (last, first) = ids.split_last().unwrap();
        let away = world.index_of(first[0]).unwrap();
        world.unit_mut(away).held = true;
        world.hold_for_computer(first[0]);
        assert!(world.combat.hits.cells(1).is_empty(), "off the map");
        world.unit_mut(away).held = false;
        for id in first {
            world.hold_for_computer(*id);
        }
        assert_eq!(world.combat.hits.cells(1)[0].count, RESPOND_ABOVE, "one each");
        assert_ne!(world.groups.sub((1, 0, LAND)).kind, groups::KIND_RESPOND, "not yet");
        world.hold_for_computer(*last);
        assert!(!world.combat.hits.waiting(), "answered inside the order");
        assert!(world.combat.hits.cells(1).is_empty(), "the cell forgotten");
        let land = world.groups.sub((1, 0, LAND));
        assert_eq!((land.kind, land.mode, land.location), (groups::KIND_RESPOND, 2, (34, 30)));
        assert!(ids.iter().all(|id| world.held_by_computer(1, *id)), "held, all alive");
        world.added.ticking = false;
    }

    /// The citizen whose death is answered has left its owner's record by then
    /// (`OnUnitKilled` 0043f736 calls 0046e246, which erases it, before 00471f8e): with a share
    /// of one citizen (75 times 0.01, rounded up) and one other alive, none is over it, so the
    /// answer's group lets nobody go. Counting the dying one as well would list the other to
    /// be killed.
    #[test]
    fn an_answer_does_not_count_the_citizen_that_died() {
        let mut attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        attributes[3].third = 0.01;
        attributes[13] = Attribute { first: 80, second: 80, third: 0.0 };
        let mut fixture = Fixture::sized(32);
        fixture.classes[2].population = 1;
        fixture.classes[2].path_obstacle = true; // as the game's citizens collide
        let (mut world, _lender) = game(&mut fixture, &attributes);
        let other = world.spawn(1, 2, 22.5, 22.5, None).unwrap();
        assert_eq!(world.record_size(1, 2), 1, "the other is on the record");
        lose_citizens(&mut world, true);
        assert_eq!(world.groups.group(1, 1).mission, Some(Mission::Attack), "a group made");
        assert_eq!(world.record_size(1, 2), 1, "only the dead have left it");
        assert!(!world.swept.holds(1, other), "one citizen is its share");
    }

    /// While a computer player thinks a death's answer waits for the hook's end
    /// (`World::answer_now`); in the trigger pass, inside the hook but after the players have
    /// stepped, it is answered inside the kill; and a world with no kit, as one loaded from a
    /// save is before its first step, leaves it waiting.
    #[test]
    fn while_a_player_thinks_or_without_a_kit_the_answer_waits() {
        let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        let mut hooked_fixture = Fixture::sized(32);
        let (mut hooked, _lender) = game(&mut hooked_fixture, &attributes);
        (hooked.hooked, hooked.thinking) = (true, true);
        lose_citizens(&mut hooked, true);
        assert!(hooked.combat.hits.waiting(), "waits for the hook's end");
        let mut triggers_fixture = Fixture::sized(32);
        let (mut triggers, _lender) = game(&mut triggers_fixture, &attributes);
        triggers.hooked = true;
        lose_citizens(&mut triggers, true);
        assert!(!triggers.combat.hits.waiting(), "answered inside the trigger pass");
        let mut bare_fixture = Fixture::sized(32);
        let (mut bare, _lender) = game(&mut bare_fixture, &attributes);
        bare.answer_kit = None;
        lose_citizens(&mut bare, true);
        assert!(bare.combat.hits.waiting(), "no kit, no answer inside the kill");
        assert_eq!(bare.answer_inside_kill(), 0, "outside a step nothing runs");
    }

    /// The first step after a load lends the kit before its commands: the hook is called once
    /// for it, and the computer players do nothing else in it (their scheduler and the
    /// swept units untouched); a world that holds a kit is not asked again.
    #[test]
    fn the_first_step_after_a_load_lends_the_kit() {
        let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        let mut fixture = Fixture::sized(32);
        let (mut world, mut computers) = game(&mut fixture, &attributes);
        world.answer_kit = None;
        let next_ms = world.computer_state.next_ms;
        let mut calls = std::vec::Vec::new();
        world.step_with(&mut |w| {
            calls.push((w.asked(), w.answer_kit.is_some()));
            if w.asked() == Asked::Kit {
                computers.step(w);
                assert_eq!(w.computer_state.next_ms, next_ms, "no think while lending");
            }
        });
        assert_eq!(calls, [(Asked::Kit, false), (Asked::Pass, true)], "lent, then the step");
        assert!(world.answer_kit.is_some(), "kept");
    }
}
