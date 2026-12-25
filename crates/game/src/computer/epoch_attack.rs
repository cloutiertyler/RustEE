//! The new-epoch attack (`FUN_00470e16`, the combat manager's, `notes/computer_players.md`
//! 3.6.2): as a computer player completes epoch 9 in play, in a game that started before it,
//! it sends a group at a hostile player drawn at random, and on a map with water and the
//! Cruiser to hand, a second group of one to four Cruisers.
//!
//! The original runs it inside the research (`EEComputerPlayer` slot 29, 0043dcbf, through
//! `RefreshForNewEpoch` 0043d330), so its draws fall where the epoch completes, and so does the
//! port: group forming needs the computer players' attributes, which they lend the world
//! (`computer::kill_answer`). The world posts the attack ([`World::post_epoch_attack`]) and
//! makes it at once ([`World::attack_for_epoch`]). Only with no kit lent does it wait for the
//! computer players' step in the same tick **[port]**: before their first step, when no epoch
//! completes.

use super::attack_group::Task;
use super::selector::{Criteria, Strategy};
use super::{Computer, Computers};
use crate::world::{PLAYER_COUNT_MAX, World};

/// The epoch whose completion sends the attack (`param_2 == 9`).
pub(super) const EPOCH: u8 = 9;
/// The water tiles a map needs for the Cruisers (`0xf9 < DAT_00917ce4`).
const WATER_TILES_MIN: u32 = 250;
/// The Cruiser (object 0xa3, `DAT_009418a0[163]` = `DAT_00941b2c`), named from the user's
/// `dbobjects`.
const CRUISER: u16 = 0xa3;
/// The Cruisers' count is drawn in `1..=4` (`FUN_005531c2(1, 4)`).
const CRUISERS: (u32, u32) = (1, 4);

impl World<'_> {
    /// Computer player `owner`'s new-epoch attack (`FUN_00470e16`), posted and, with the kit
    /// lent, made there and then. Returns how many groups it formed.
    pub(crate) fn attack_for_epoch(&mut self, owner: u8, epoch: u8) -> u32 {
        if !self.post_epoch_attack(owner, epoch) || self.thinking {
            return 0;
        }
        let Some(kit) = self.answer_kit else { return 0 };
        assert!(self.computer_state.started, "a kit is lent once the players start");
        let formed = kit.computers().take_epoch_attacks(self);
        assert_eq!(self.computer_state.epoch_attacks, 0, "made");
        formed
    }

    /// Posts computer player `owner`'s new-epoch attack, when `epoch` is 9
    /// and its game started before epoch 9 (the tech tree's `+0x4e8`). The research is never
    /// part of a load here (`DAT_00918e98` clear), and a game is in play (`DAT_00918e94`
    /// byte 3). Returns whether it was posted.
    pub(crate) fn post_epoch_attack(&mut self, owner: u8, epoch: u8) -> bool {
        assert!(usize::from(owner) < PLAYER_COUNT_MAX, "a player slot");
        assert!(owner != 0, "the world researches no epoch");
        let posted = epoch == EPOCH && self.starting_epoch(owner) < EPOCH;
        if posted {
            self.computer_state.epoch_attacks |= 1 << owner;
        }
        assert!(!posted || self.computer_state.epoch_attacks >> owner & 1 == 1, "posted");
        posted
    }
}

/// The constructor's task (`EECPAGTask` 00441fb3: kind 0, inactive) naming `enemy`, its
/// location empty (0047c4e8): what every caller of `CreateGroupFromStrategy` here hands it, the
/// group's sub-groups each finding their own region, post or target on entering state 0.
pub(super) fn constructed(computer: &Computer, enemy: u8) -> Task {
    assert!(enemy != computer.player, "another player, or the world's");
    let task = Task::inactive(enemy, (0, 0), 0);
    assert!(!task.active, "no task to take");
    task
}

impl Computers<'_> {
    /// The new-epoch attacks posted this tick ([`World::post_epoch_attack`]), in slot order.
    /// Returns how many groups they formed.
    pub(super) fn take_epoch_attacks(&mut self, world: &mut World<'_>) -> u32 {
        let posted = core::mem::take(&mut world.computer_state.epoch_attacks);
        let mut formed = 0u32;
        for slot in 1..PLAYER_COUNT_MAX {
            if posted >> slot & 1 == 0 {
                continue;
            }
            let player = u8::try_from(slot).expect("a slot");
            let Some(computer) = super::demand::held(world, player) else { continue };
            self.load_player(world, player);
            formed += self.epoch_attack(computer, world);
            super::demand::put_back(world, computer);
        }
        assert_eq!(world.computer_state.epoch_attacks, 0, "emptied");
        assert!(formed <= 2 * u32::try_from(PLAYER_COUNT_MAX).expect("17"), "two groups each");
        formed
    }

    /// `FUN_00470e16` once its tests hold: a hostile player is drawn (`PickRandomHostilePlayer`
    /// 0047d99a, one draw when any; with none, the world's player); a group is made from a strategy
    /// aimed at that player (`CreateGroupFromStrategy` 0045106c, `computer::attack_group`) of
    /// mission 1, favorites on, and two criteria, kind 2 (priests, prophets and heroes) then
    /// kind 0 (counter picks), its task the constructor's (kind 0, inactive) naming the player.
    /// Then, on a map of at least 250 water tiles whose Cruiser's tech is available (node slot
    /// 1), one draw `U(1, 4)` presets the size of a second strategy, mission 1, favorites off, of
    /// one kind 3 criterion: that many Cruisers. Returns how many groups formed.
    pub(super) fn epoch_attack(&self, computer: &mut Computer, world: &mut World<'_>) -> u32 {
        let player = computer.player;
        // With nobody hostile the pick names the world's player (`DAT_00918374`).
        let enemy = super::defense::random_hostile(world, player);
        let mut formed = 0u32;
        let task = constructed(computer, enemy);
        if self.create_group_from_strategy(computer, world, task, Strategy::of_mission(1)).is_some()
        {
            formed += 1;
        }
        let (water, _) = super::selector::tiles(world);
        let cruiser = world.rules.classes.get(usize::from(CRUISER)).is_some()
            && super::military::trainable(world, player, CRUISER);
        if water >= WATER_TILES_MIN && cruiser {
            let count = world.random_integer(CRUISERS.0, CRUISERS.1);
            let strategy = Strategy {
                favorites: false,
                size: count,
                criteria: Criteria::Class(CRUISER),
                ..Strategy::of_mission(1)
            };
            if self.create_group_from_strategy(computer, world, task, strategy).is_some() {
                formed += 1;
            }
            assert!((CRUISERS.0..=CRUISERS.1).contains(&count), "drawn in its bounds");
        }
        assert!(enemy != player, "another player");
        assert!(formed <= 2, "two strategies at most");
        formed
    }
}

#[cfg(test)]
mod tests {
    use crate::computer::groups::Mission;
    use crate::computer::{ATTRIBUTE_COUNT, Attribute, Computers, Difficulty, Roster};
    use crate::world::tests::Fixture;

    /// The new-epoch attack (`FUN_00470e16`): epoch 9 in a game started at epoch 0 posts it,
    /// another epoch or a game started at 9 does not; taken, it draws the hostile player (2,
    /// the only one) and makes a group of mission kind 1 (a defence) sized against it
    /// (attribute 87, nobody of player 2's armed: one place, doubled by the move of a land count
    /// with no candidate), whose land request two of computer 1's three idle fighters fill, aimed at player 2's town center, its sub-group posted to an
    /// area. A map without water sends no Cruisers. The mailbox is empty afterwards.
    #[test]
    fn epoch_nine_sends_an_attack() {
        let mut fixture = Fixture::sized(32);
        fixture.players = 3;
        // A fighter the selector can pick (a unit kind, its tech available).
        (fixture.classes[1].tech_id, fixture.classes[1].unit_kind) = (9000, 1);
        // A building's unit class (2), standing still: the region a kind 0 task needs.
        (fixture.classes[4].unit_class, fixture.classes[4].maximum_velocity) = (2, 0.0);
        let mut world = fixture.world(7);
        world.set_war(1, 2, true);
        world.set_war(2, 1, true);
        world.spawn(2, 4, 38.5, 38.5, None).unwrap();
        // Three fighters the personnel holds (`computer::personnel`).
        for x in [28.5, 29.5, 30.5] {
            let id = world.spawn(1, 1, x, 30.5, None).unwrap();
            world.personnel[1].insert(1, id);
        }
        let mut attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        attributes[87] = Attribute { first: 30, second: 60, third: 0.0 };
        let roster = Roster { citizen: 2, town_center: 4, ..Roster::default() };
        let mut computers = Computers::new(&world, 1 << 1, &attributes, roster, Difficulty::Medium);
        computers.start(&mut world);
        // The land favorite the selector fills the group with (class 1, which the candidate
        // lists leave out as the priest's id).
        world.computer_state.players[1].as_mut().expect("a computer player").favorite = Some(1);
        assert!(!world.post_epoch_attack(1, 8), "epoch 8 sends nothing");
        world.starting_epochs[1] = 9;
        assert!(!world.post_epoch_attack(1, 9), "a game started at epoch 9 sends nothing");
        world.starting_epochs[1] = 0;
        let kit = world.answer_kit.take();
        assert_eq!(world.attack_for_epoch(1, 9), 0, "no kit: posted for the step");
        assert_eq!(world.computer_state.epoch_attacks, 2, "posted");
        world.computer_state.epoch_attacks = 0;
        world.answer_kit = kit;
        assert!(world.answer_kit.is_some(), "the start lent it");
        let before = world.random_state();
        assert_eq!(world.attack_for_epoch(1, 9), 1, "one group, no Cruisers, made at once");
        assert_ne!(world.random_state(), before, "drawn");
        assert_eq!(world.computer_state.epoch_attacks, 0, "taken");
        let group = world.groups.of(1).iter().find(|g| g.mission.is_some()).expect("a group");
        assert_eq!(group.mission, Some(Mission::Defend), "mission kind 1");
        assert_eq!(group.enemy, 2, "at the hostile player");
        // One place against nobody armed; the land list is empty (class 1 is left out as the
        // priest's id), so the move gives land its own count again (`FUN_00494b46`).
        let slot = world.groups.first(1);
        assert_eq!(world.groups.members(1, slot), 2, "sized against nobody armed");
        let land = world.groups.sub((1, slot, crate::computer::intelligence::LAND));
        assert_eq!(
            (land.held_count(), land.post),
            (2, crate::computer::groups::POST_AREA),
            "posted"
        );
        assert_eq!(group.point, (0, 0), "no place: the task names the player alone");
        assert_eq!(computers.take_epoch_attacks(&mut world), 0, "once");
    }
}
