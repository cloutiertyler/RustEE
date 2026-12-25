//! The computer players' answer to wonders (`notes/computer_players.md` 5.1, wonder mode).
//!
//! When a player gains a wonder with victory allowed (`EEPlayer::OnUnitGained` 00555ce7, the
//! game's `+0xb96`), every other player is told (slot 0xd4); a computer player's (slot 53,
//! 0043ff5f) hands it to its combat manager's `RespondToWonder_00472bc1`: its own or a friend's
//! wonder is defended (`DefendWonder_0047283e`), an enemy's attacked (`AttackEnemyWonder_00472427`),
//! which also marks a wonder target pending (`+0x60`) for the launcher. Each re-tasks some of
//! the attack commander's sub-groups and makes new groups with a task at the wonder. While an
//! enemy team holds the wonders to win (`+0x61`), the combat manager re-checks every 150 s
//! (`CheckEnemyWonders_00472120`, the times at `+0x34`) and attacks one of its wonders drawn at
//! random.
//!
//! The port posts the notice from the world's wonder stamp, and the key from the command, and
//! answers them there and then with the kit the computer players lend the world
//! (`computer::kill_answer`, [`World::answer_wonders`]), as the original calls slot 53 and
//! 005346e4 inside the gain and the command; only with no kit lent (before the first step after
//! a start or a load) or while a computer player thinks do they wait for the computer players'
//! step **[port]**. The wonder's town is the one its owner's towns give it
//! (`computer::towns::unit_town_near_water`, its `+0x98`). As read (`groups::holds`, `groups::pursues`): a sub-group's task of kind 11 holds the
//! wonder as kind 1 does (every test and dispatch takes them alike), and kinds 7 and 12 go after
//! the wonder through state 6006 (`groups`). The lines said (`computer::chat`): 12000 to an
//! attacked wonder's owner and, once a team is marked winning, its friends, 0x2f44 to a
//! defended wonder's owner, and the key's 0x30d4 to everyone.

use super::groups;
use super::intelligence::SEA;
use super::{Computer, Computers, Difficulty};
use crate::participants::Asked;
use crate::scalar::X87;
use crate::world::{PLAYER_COUNT_MAX, World};

/// Notices the world may post before the computer players step (port-only bound).
pub const NOTICES_MAX: usize = 8;
/// The words the watch saves as: the notices' count and ids, then three a player.
pub const WATCH_WORDS: usize = 2 + 2 * NOTICES_MAX + 3 * PLAYER_COUNT_MAX;
/// How long after a wonder attack the next check comes (`+0x34`: now + 150000).
pub const CHECK_MS: u32 = 150_000;
/// The task kinds and modes the wonder tasks carry: the defence (kind 11, mode 2), the attack
/// (kind 12, mode 3) and the launcher's (kind 7, mode 3).
const DEFEND_KIND: u8 = 11;
const ATTACK_KIND: u8 = 12;
const ATTACK_MODE: u8 = 3;
/// The fewest sub-groups a share is taken of (`uVar6 < 4` skips).
const SHARE_SUBGROUPS_MIN: usize = 4;
/// The groups an attack at a winning team's wonder makes.
const WINNING_GROUPS: u32 = 5;
/// What a computer player says attacking a wonder (12000) and defending one (0x2f44).
const WONDER_ATTACK_LINE: u16 = 12_000;
const WONDER_DEFENCE_LINE: u16 = 0x2f44;
/// What it says answering the attack-player key (0x30d4), on every machine.
const KEY_LINE: u16 = 0x30d4;
/// The shares of the sub-groups an attack and a defence re-task, by difficulty (easy, medium,
/// hard; `DAT_00825508` 0.05, `DAT_008254f0` 0.1, `DAT_00825450` 0.25, `DAT_00825998` 0.4,
/// `DAT_008254e8` 0.3, `DAT_008254ec` 0.2, `DAT_00825504` 0.15, read in the binary).
const ATTACK_SHARES: [(f32, f32); 3] = [(0.05, 0.1), (0.1, 0.25), (0.25, 0.4)];
const DEFEND_SHARES: [(f32, f32); 3] = [(0.3, 0.4), (0.2, 0.3), (0.1, 0.15)];
/// The unit set of wonders (`crate::victory`'s).
const WONDERS_SET: i32 = 132;
const _: () = assert!(NOTICES_MAX <= 255, "a count in a byte");
const _: () = assert!(PLAYER_COUNT_MAX < 0x80, "a slot below the defend flag's bit");

/// One computer player's wonder flags: a wonder target pending for the launcher (`+0x60`),
/// an enemy team holding the wonders to win (`+0x61`), and the next check's time (`+0x34`'s
/// front, the only entry it holds).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Flags {
    pub pending: bool,
    pub winning: bool,
    pub check_ms: Option<u32>,
}

/// The notices posted and not yet answered, the attack-player keys pressed and not yet run
/// (the sender, with the defend flag in the high bit), and each player's flags.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Watch {
    notices: [u32; NOTICES_MAX],
    count: u8,
    calls: [u8; NOTICES_MAX],
    call_count: u8,
    pub flags: [Flags; PLAYER_COUNT_MAX],
}

impl Watch {
    pub const EMPTY: Watch = Watch {
        notices: [0; NOTICES_MAX],
        count: 0,
        calls: [0; NOTICES_MAX],
        call_count: 0,
        flags: [Flags { pending: false, winning: false, check_ms: None }; PLAYER_COUNT_MAX],
    };

    /// Whether a notice or a key waits to be answered.
    pub fn pending(&self) -> bool {
        let pending = self.count > 0 || self.call_count > 0;
        assert!(usize::from(self.count) <= NOTICES_MAX, "bounded notices");
        assert!(usize::from(self.call_count) <= NOTICES_MAX, "bounded keys");
        pending
    }

    /// Whether anything is kept, which the checksum then covers.
    pub fn any(&self) -> bool {
        let any = *self != Watch::EMPTY;
        assert!(any || self.call_count == 0, "no call kept in the empty watch");
        assert!(usize::from(self.call_count) <= NOTICES_MAX, "bounded");
        any
    }

    /// Its words for the save and the checksum.
    pub fn visit(&self, visit: &mut dyn FnMut(u32)) {
        let mut words = 0usize;
        let mut visit = |word: u32| {
            words += 1;
            visit(word);
        };
        visit(u32::from(self.count));
        self.notices.iter().copied().for_each(&mut visit);
        visit(u32::from(self.call_count));
        self.calls.iter().for_each(|c| visit(u32::from(*c)));
        for flags in &self.flags {
            visit(u32::from(flags.pending) | u32::from(flags.winning) << 1);
            visit(u32::from(flags.check_ms.is_some()));
            visit(flags.check_ms.unwrap_or(0));
        }
        assert!(usize::from(self.count) <= NOTICES_MAX, "bounded");
        assert_eq!(words, WATCH_WORDS, "a fixed layout");
    }

    /// The watch from the words [`Watch::visit`] gives; `None` for words no watch makes.
    pub fn read(next: &mut dyn FnMut() -> Option<u32>) -> Option<Watch> {
        let mut watch = Watch::EMPTY;
        let count = next()?;
        if crate::map::index(count) > NOTICES_MAX {
            return None;
        }
        watch.count = u8::try_from(count).expect("checked");
        for notice in &mut watch.notices {
            *notice = next()?;
        }
        let calls = next()?;
        if crate::map::index(calls) > NOTICES_MAX {
            return None;
        }
        watch.call_count = u8::try_from(calls).expect("checked");
        for call in &mut watch.calls {
            *call = u8::try_from(next()?).ok()?;
        }
        if watch.calls[usize::from(watch.call_count)..].iter().any(|c| *c != 0) {
            return None;
        }
        for flags in &mut watch.flags {
            let (bits, timed, at) = (next()?, next()?, next()?);
            if bits > 3 || timed > 1 || (timed == 0 && at != 0) {
                return None;
            }
            *flags = Flags {
                pending: bits & 1 == 1,
                winning: bits >> 1 == 1,
                check_ms: (timed == 1).then_some(at),
            };
        }
        let unposted = &watch.notices[usize::from(watch.count)..];
        if unposted.iter().any(|n| *n != 0) {
            return None;
        }
        assert!(usize::from(watch.count) <= NOTICES_MAX, "bounded");
        Some(watch)
    }
}

impl World<'_> {
    /// The wonder `id` was gained: with victory allowed, the other players are told
    /// (`OnUnitGained` 00555ce7, slot 0xd4 on each); the caller has the computer players answer
    /// ([`World::answer_wonders`]). Returns whether it was posted.
    pub(crate) fn post_wonder_notice(&mut self, id: u32) -> bool {
        let watch = &mut self.combat.wonders;
        let at = usize::from(watch.count);
        if !self.conquest {
            return false;
        }
        crate::room::place("wonders to answer", at, NOTICES_MAX);
        watch.notices[at] = id;
        watch.count += 1;
        assert!(usize::from(watch.count) <= NOTICES_MAX, "bounded");
        assert!(id != 0 || at == 0 || watch.notices[at - 1] != 0, "posted in order");
        true
    }
}

impl World<'_> {
    /// Answers the notices and keys just posted there and then (`OnUnitGained` 00555ce7 →
    /// slot 0xd4 → slot 53 0043ff5f → `RespondToWonder_00472bc1`; `EEMAttackPlayers::Execute`
    /// 004b3851 → `FUN_005346e4`), with the kit the computer players lend, when none of them is
    /// thinking and no other answer is running. Returns how many computer players answered a
    /// notice.
    pub(crate) fn answer_wonders(&mut self) -> u32 {
        if !self.combat.wonders.pending() || self.thinking || self.asked != Asked::Pass {
            return 0;
        }
        let Some(kit) = self.answer_kit else { return 0 };
        assert!(self.computer_state.started, "a kit is lent once the players start");
        let tick = self.tick();
        self.asked = Asked::Answers;
        let answered = kit.computers().take_wonder_notices(self);
        self.asked = Asked::Pass;
        assert!(!self.combat.wonders.pending(), "every notice and key answered");
        assert_eq!(self.tick(), tick, "answering does not step");
        answered
    }

    /// The attack-player key from `player` (`EEMAttackPlayers::Execute` 004b3851): run by the
    /// computer players, there and then when they can ([`World::answer_wonders`]). Returns
    /// whether it was posted.
    pub(crate) fn post_attack_players(&mut self, player: u8, defend: bool) -> bool {
        let watch = &mut self.combat.wonders;
        let at = usize::from(watch.call_count);
        if at >= NOTICES_MAX || usize::from(player) >= PLAYER_COUNT_MAX {
            return false;
        }
        assert!(player < 1 << 7, "the player fits below the defend bit");
        watch.calls[at] = player | u8::from(defend) << 7;
        watch.call_count += 1;
        assert!(usize::from(watch.call_count) <= NOTICES_MAX, "bounded");
        true
    }
}

/// The wonders the members of `owner`'s team hold (each member's `+0x8f8` list).
fn team_wonders(world: &World<'_>, owner: u8) -> u32 {
    let mask = team_mask(world, owner);
    let held = world
        .units()
        .iter()
        .filter(|u| u.alive && u.wonder_listed && mask >> u.owner & 1 == 1)
        .count();
    assert!(owner != 0 || mask != 0, "a team");
    assert!(held <= world.units().len(), "a count of units");
    u32::try_from(held).expect("bounded by the units")
}

/// The most wonders of one team the check chooses among. The original's list grows; eight players
/// with every kind of wonder several times over stay under this.
const WONDERS_MAX: usize = 256;

/// `team`'s wonders as `FUN_00472120` lists them: its members from the last to
/// join, each one's in its own list's order, a foundation among them and one fallen but not yet
/// deleted (the walk, 00472306 on, asks nothing of its hit points); the first of the array. Each
/// comes with the member whose list holds it, its owner to all that the attack asks: one given
/// away this tick is still there ([`World::listed_classes`]).
fn wonders_of(world: &World<'_>, team: &crate::teams::Team) -> ([(u32, u8); WONDERS_MAX], usize) {
    let mut wonders = [(0u32, 0u8); WONDERS_MAX];
    let mut found = 0usize;
    for member in team.members().rev().filter(|m| *m < world.player_count()) {
        for (class, unit) in world.listed_classes(member) {
            let listed = world.rules.catalog.in_set(WONDERS_SET, class);
            if listed {
                crate::room::push("wonders of a team", &mut wonders, &mut found, (unit.id, member));
            }
        }
    }
    assert!(found <= WONDERS_MAX, "bounded");
    assert!(found == 0 || team.count() > 0, "a member's");
    (wonders, found)
}

/// The players of the team at `player`'s team index (`GetTeamIndex_0055701a`, 0 when it is in
/// none, so team 0's then, as the original reads it), a bit a slot; the player alone in a world
/// with no teams **[port: the original's list always holds one]**.
fn team_mask(world: &World<'_>, player: u8) -> u32 {
    let index = usize::from(world.team_index(player));
    let mask = world.teams().all().get(index).map_or(1 << player, crate::teams::Team::mask);
    assert!(mask & 1 << player != 0 || !world.teams().is_empty(), "the player alone");
    assert!(mask & !((1 << PLAYER_COUNT_MAX) - 1) == 0, "slots only");
    mask
}

/// Whether `id` is a wonder (its tech's kind 4, the port's wonder set).
pub(super) fn is_wonder(world: &World<'_>, id: u32) -> bool {
    let wonder = world.unit(id).is_some_and(|u| is_wonder_class(world, u.class));
    assert!(!wonder || world.unit(id).is_some(), "a unit");
    wonder
}

/// Whether `class` is a wonder's.
pub(super) fn is_wonder_class(world: &World<'_>, class: u16) -> bool {
    assert!(usize::from(class) < world.rules.classes.len(), "a class of the rules");
    world.rules.catalog.in_set(WONDERS_SET, class)
}

/// Whether `id` is a wonder whose owner is still in the game and whose team holds the wonders to
/// win (`ComputeGroupSize_00495569`, 004955bb to 00495660: needed at most held, so 0 always).
pub(super) fn winning_wonder(world: &World<'_>, id: u32) -> bool {
    let Some(owner) = world.unit(id).map(|u| u.owner) else { return false };
    let wonder = is_wonder(world, id) && !world.out(owner);
    let winning = wonder && u32::from(world.wonders_needed()) <= team_wonders(world, owner);
    assert!(!winning || wonder, "a wonder");
    assert!(!winning || !world.out(owner), "a player still in");
    winning
}

/// Whether a team `player` is not in holds the wonders to win (`HasEnoughWonders` 0052c3a0,
/// never when none are needed), as the population target asks it (0042f7fa to 0042f85b).
pub(super) fn other_team_wins(world: &World<'_>, player: u8) -> bool {
    let needed = u32::from(world.wonders_needed());
    if needed == 0 {
        return false;
    }
    let mut held = [0u32; PLAYER_COUNT_MAX];
    for (_, unit) in world.kept_units().filter(|(_, u)| u.alive && u.wonder_listed) {
        held[usize::from(unit.owner)] += 1;
    }
    let wins = world.teams().all().iter().map(crate::teams::Team::mask).any(|mask| {
        let members = (0..PLAYER_COUNT_MAX).filter(|m| mask >> m & 1 == 1);
        mask >> player & 1 == 0 && members.map(|m| held[m]).sum::<u32>() >= needed
    });
    assert!(!wins || held.iter().any(|h| *h > 0), "a wonder stands");
    assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player slot");
    wins
}

/// A unit's tile (`+0x1c`, `+0x20`) as the task's point.
fn tile16(world: &World<'_>, unit: &crate::units::Unit) -> (u16, u16) {
    let (x, y) = world.anchor(unit);
    let tile = (u16::try_from(x).unwrap_or(u16::MAX), u16::try_from(y).unwrap_or(u16::MAX));
    assert!(u32::from(tile.0) <= x, "never past the unit");
    assert!(u32::from(tile.1) <= y, "never past the unit");
    tile
}

/// The sub-groups the wonder may re-task (`FUN_004738d6`, each group's `FUN_00473ad9` with the
/// test `FUN_00473b26`): the groups from the last, each one's sub-groups from the last, leaving
/// out one already attacking a wonder (active, mode 3, a wonder its target) and the ships'
/// (type 1, the parted ships' too) unless the wonder's town lies by water, and the transports
/// (types 3 and 4) always; the submarines' (type 6) always may, and one still waiting for its
/// first unit counts as any other. Returns how many, as (group slot, place in the group:
/// [`groups::places_of`]).
fn eligible(
    world: &World<'_>,
    player: u8,
    by_water: bool,
) -> ([(u8, u16); groups::store::KEPT_MAX], usize) {
    let mut found = [(0u8, 0u16); groups::store::KEPT_MAX];
    let mut count = 0usize;
    for slot in (0..groups::GROUPS_MAX).rev() {
        let group = world.groups.group(player, slot);
        if group.mission.is_none() {
            continue;
        }
        for place in world.groups.fighting(player, slot).rev() {
            let sub = world.groups.view((player, slot, place));
            let at_wonder = sub.active
                && sub.mode == ATTACK_MODE
                && sub.target.is_some_and(|t| is_wonder(world, t));
            // One whose units are all still to come stands in the vector like any other.
            // `FUN_00473b26` asks for type 1 alone: neither submarines nor hurricanes.
            let ships = groups::type_at(place) == SEA
                && !(groups::is_submarine(place) || groups::is_storm(place));
            if sub.occupied() && !at_wonder && (!ships || by_water) {
                found[count] =
                    (u8::try_from(slot).expect("small"), u16::try_from(place).expect("small"));
                count += 1;
            }
        }
    }
    assert!(count <= found.len(), "a sub-group each at most");
    assert!(player != 0, "the world has no groups");
    assert!(found[..count].iter().all(|f| usize::from(f.1) < groups::SUBS), "places");
    (found, count)
}

/// `FUN_00470ff5(player)`: of the player's complex units whose tech is not of kind 4 (not
/// wonders), the most valued, the first of the most in the player's list's order (`+0x450` from
/// its head, into a multimap ordered by `greater`): its class's threat value (`+0x540`), plus
/// 5000 for a building class (slot 0x54) that is no wall piece (`+0x612`) and does not move
/// (`+0x430` 0), else 10, plus the influence grid's value at its tile's cell for the player
/// (`FUN_004446ef`, [`super::influence::player_at`]), 0 for a unit off the map. So of like units
/// the one standing among the most of its owner's is taken. One fallen and not yet deleted is
/// scored like any other, and one replaced or given away this tick as what it was
/// ([`World::listed_classes`]), `player`'s still.
pub(super) fn most_valued(world: &World<'_>, player: u8) -> Option<u32> {
    let mut best: Option<(u32, i64)> = None;
    for (listed_as, unit) in world.listed_classes(player) {
        let class = &world.rules.classes[usize::from(listed_as)];
        let teched = crate::techs::find(world.rules.techs, class.tech_id).is_some();
        let wonder = world.rules.catalog.in_set(WONDERS_SET, listed_as);
        if !crate::units::is_complex(class, listed_as) || !teched || wonder {
            continue;
        }
        let building = crate::units::is_building(class)
            && !world.rules.catalog.in_set(crate::repair_sites::WALL_SET, listed_as)
            && class.maximum_velocity == 0.0;
        let around = world
            .index_of(unit.id)
            .and_then(|index| super::influence::anchor_cell(world, index))
            .and_then(|(x, y)| Some((u32::try_from(x).ok()?, u32::try_from(y).ok()?)))
            .map_or(0, |cell| super::influence::player_at(world, player, cell));
        let value = i64::from(class.threat_value) + i64::from(around);
        let score = value + if building { 5000 } else { 10 };
        if best.is_none_or(|(_, b)| score > b) {
            best = Some((unit.id, score));
        }
    }
    assert!(player != 0 || best.is_none() || world.player(0).is_some(), "a player's units");
    assert!(best.is_none_or(|(_, s)| s >= 10), "a score of 10 at least");
    best.map(|(id, _)| id)
}

/// Halves the defence commander's re-supply time (`+0x3c`, a game time) and the expiry of every
/// package it keeps (`+0x34` of each in its map), as the attack-player key's work does; an
/// unarmed timer stays so.
fn halve_replenish(computer: &mut Computer, world: &mut World<'_>) {
    for package in &mut world.aid[usize::from(computer.player)] {
        package.expiry_ms >>= 1;
    }
    let before = computer.replenish_ms;
    if computer.replenish_ms != u32::MAX {
        computer.replenish_ms >>= 1;
    }
    assert!(computer.replenish_ms <= before, "never later");
    assert!(computer.replenish_ms != u32::MAX / 2 + 1, "never armed from unarmed");
}

/// The task a wonder hands a sub-group.
#[derive(Clone, Copy, Debug)]
struct WonderTask {
    kind: u8,
    mode: u8,
    tile: (u16, u16),
    wonder: u32,
    /// The player it is against (`+0x20`): one drawn for a defence, the wonder's owner for an
    /// attack.
    enemy: u8,
}

impl Computers<'_> {
    /// The notices posted since the last step, in order: each goes to every computer player
    /// other than the wonder's owner, in slot order. Returns how many answered.
    pub(super) fn take_wonder_notices(&mut self, world: &mut World<'_>) -> u32 {
        let count = usize::from(world.combat.wonders.count);
        let notices = world.combat.wonders.notices;
        world.combat.wonders.notices = [0; NOTICES_MAX];
        world.combat.wonders.count = 0;
        let mut answered = 0u32;
        for wonder in &notices[..count] {
            let Some(owner) = world.unit(*wonder).filter(|u| u.alive).map(|u| u.owner) else {
                continue;
            };
            for slot in 0..world.player_count() {
                if slot == owner {
                    continue;
                }
                let Some(computer) = super::demand::held(world, slot) else { continue };
                self.load_player(world, slot);
                self.respond_to_wonder(computer, world, *wonder);
                super::demand::put_back(world, computer);
                answered += 1;
            }
        }
        let (calls, call_count) = (world.combat.wonders.calls, world.combat.wonders.call_count);
        world.combat.wonders.calls = [0; NOTICES_MAX];
        world.combat.wonders.call_count = 0;
        for call in &calls[..usize::from(call_count)] {
            self.attack_players(world, call & 0x7f, call >> 7 == 1);
        }
        assert_eq!(world.combat.wonders.count, 0, "emptied");
        assert!(answered as usize <= count * PLAYER_COUNT_MAX, "a player a notice at most");
        answered
    }

    /// `FUN_005346e4(sender, defend)`, the attack-player key's work: the live computer players
    /// (`+0x9b4` set, not out), in slot order, go to two lists: the sender itself and those it
    /// holds no hostile stance toward (its `+0x9e4` word zero) to the friends, the rest to the
    /// enemies. Each enemy, from the last, runs `FUN_0046ffb7(sender)`; with `defend`, each
    /// friend, from the last, `FUN_004700e9(sender)`.
    fn attack_players(&mut self, world: &mut World<'_>, sender: u8, defend: bool) {
        if world.player(sender).is_none() {
            return;
        }
        assert!(usize::from(sender) < PLAYER_COUNT_MAX, "a sender in a slot");
        let (mut friends, mut enemies) = ([0u8; PLAYER_COUNT_MAX], [0u8; PLAYER_COUNT_MAX]);
        let (mut friend_count, mut enemy_count) = (0usize, 0usize);
        for slot in 1..world.players_in_use() {
            let thinking = world.computer_state.players[usize::from(slot)].is_some();
            if !thinking || world.player(slot).is_none() || world.out(slot) {
                continue;
            }
            if slot == sender || !world.at_war(sender, slot) {
                friends[friend_count] = slot;
                friend_count += 1;
            } else {
                enemies[enemy_count] = slot;
                enemy_count += 1;
            }
        }
        for (slot, attack) in enemies[..enemy_count]
            .iter()
            .rev()
            .map(|s| (*s, true))
            .chain(friends[..friend_count].iter().rev().map(|s| (*s, false)).filter(|_| defend))
        {
            let Some(computer) = super::demand::held(world, slot) else { continue };
            self.load_player(world, slot);
            if attack {
                self.attack_player(computer, world, sender);
            } else {
                self.defend_player(computer, world, sender);
            }
            super::demand::put_back(world, computer);
        }
        assert!(friend_count + enemy_count < PLAYER_COUNT_MAX, "the computer players at most");
        assert!(!enemies[..enemy_count].contains(&sender), "the sender is no enemy of itself");
    }

    /// `FUN_0046ffb7(sender)`: when neither is out, the sender is another player this one holds
    /// a hostile stance toward, and the sender's most valued unit (`FUN_00470ff5`) has an owner
    /// still in, that unit is attacked as an enemy wonder is (`AttackEnemyWonder_00472427`); the
    /// line 0x30d4 goes to every person (`computer::chat`), and its sound is the presentation's
    /// (its three draws come from the global generator 0x8d2638, not the simulation's); then
    /// the defence's re-supply time (`replenish_ms`, `+0x3c`) and its packages' expiries
    /// (`+0x34`) are halved.
    fn attack_player(&self, computer: &mut Computer, world: &mut World<'_>, sender: u8) {
        let player = computer.player;
        if world.out(sender) || world.out(player) || sender == player {
            return;
        }
        if !world.at_war(player, sender) {
            return;
        }
        let Some(unit) = most_valued(world, sender) else { return };
        assert!(world.at_war(player, sender), "only an enemy's unit is attacked");
        self.attack_wonder(computer, world, (unit, sender));
        // Then the line 0x30d4 for 15 s, on every machine: the send has no test of the person
        // (0046ffb7 → `FUN_00484eb3`).
        world.say_to(player, super::chat::EVERYONE, KEY_LINE, super::chat::ANSWER_MS);
        halve_replenish(computer, world);
        assert!(sender != player, "another player");
    }

    /// `FUN_004700e9(sender)`: when the sender is still in and has a most valued unit, it is
    /// defended (`DefendWonder_0047283e`), then the re-supply times are halved as above.
    fn defend_player(&self, computer: &mut Computer, world: &mut World<'_>, sender: u8) {
        if world.out(sender) {
            return;
        }
        let Some(unit) = most_valued(world, sender) else { return };
        assert!(world.unit(unit).is_some_and(|u| u.owner == sender || u.rebuilt), "its own");
        self.defend_wonder(computer, world, (unit, sender));
        halve_replenish(computer, world);
        assert!(world.unit(unit).is_some(), "a unit of the sender's");
    }

    /// `RespondToWonder_00472bc1`: nothing when the player or the wonder's owner is out; the
    /// player's own or a friend's wonder is defended; an enemy's makes the launcher's target
    /// pending, is attacked, and while an enemy team holds the wonders to win, the next check is
    /// timed 150 s on when none is.
    fn respond_to_wonder(&self, computer: &mut Computer, world: &mut World<'_>, wonder: u32) {
        let player = computer.player;
        let owner = world.unit(wonder).map_or(0, |u| u.owner);
        let out = |world: &World<'_>, p: u8| world.player(p).is_none() || world.out(p);
        if out(world, player) || out(world, owner) {
            return;
        }
        if owner == player || !world.at_war(player, owner) {
            self.defend_wonder(computer, world, (wonder, owner));
            return;
        }
        assert!(owner != player, "an enemy's wonder");
        world.combat.wonders.flags[usize::from(player)].pending = true;
        self.attack_wonder(computer, world, (wonder, owner));
        let now = world.now_milliseconds();
        let flags = &mut world.combat.wonders.flags[usize::from(player)];
        if flags.winning && flags.check_ms.is_none() {
            flags.check_ms = Some(now.saturating_add(CHECK_MS));
        }
        assert!(world.combat.wonders.flags[usize::from(player)].pending, "the launcher's target");
    }

    /// The share of the eligible sub-groups a wonder takes (`AttackEnemyWonder` 004725f0,
    /// `DefendWonder` 004729fe): with at least four, one draw in the difficulty's range times
    /// their number, stored, rounded up, at most all of them; with fewer, or a wonder that stands
    /// in no town of its owner's (`in_town`, 004725a6), none and no draw. Nor for a difficulty
    /// outside 0 to 2, a trigger's, which goes past all three draws (004725e1, 004729e3).
    fn wonder_share(
        &self,
        world: &mut World<'_>,
        shares: [(f32, f32); 3],
        (in_town, eligible): (bool, usize),
    ) -> usize {
        if !in_town || eligible < SHARE_SUBGROUPS_MIN {
            return 0;
        }
        let (low, high) = match self.difficulty {
            Difficulty::Easy => shares[0],
            Difficulty::Medium => shares[1],
            Difficulty::Hard => shares[2],
            Difficulty::Other => return 0,
        };
        let count = X87::load_double(f64::from(u32::try_from(eligible).expect("small")));
        let scaled = (world.random_range_unrounded(low, high) * count).store();
        let mut taken = X87::load(scaled).round();
        if (taken as f32) < scaled {
            taken += 1;
        }
        let taken = usize::try_from(taken.max(0)).unwrap_or(0).min(eligible);
        assert!(taken <= eligible, "at most all");
        assert!(scaled >= 0.0, "a share of a count");
        taken
    }

    /// Hands `task` to the first `taken` of the eligible sub-groups, the last first (slot 5 on
    /// each, with its aggressiveness draw).
    fn retask(world: &mut World<'_>, player: u8, chosen: &[(u8, u16)], task: WonderTask) {
        for (slot, type_) in chosen.iter().rev() {
            let mut sub = world.groups.sub((player, usize::from(*slot), usize::from(*type_)));
            groups::take_given_task(
                world,
                &mut sub,
                groups::type_at(usize::from(*type_)),
                (task.kind, task.mode),
                (task.tile, Some(task.wonder), task.enemy),
            );
            world.groups.put((player, usize::from(*slot), usize::from(*type_)), &sub);
        }
        assert!(chosen.len() <= groups::store::KEPT_MAX, "the groups' sub-groups");
        assert!(player != 0, "the world has no groups");
    }

    /// `DefendWonder_0047283e`: a hostile player drawn (`PickRandomHostilePlayer`), the task kind
    /// 11, mode 2, active, at the wonder. When the owner's team holds fewer wonders than victory
    /// needs, a share of the eligible sub-groups takes it; otherwise all of them. Then one group
    /// is made of it (`CreateAttackGroup_00450f36(task, 1)`, `computer::attack_group`: sized as a
    /// defence, each sub-group taking the task as it is made).
    fn defend_wonder(
        &self,
        computer: &mut Computer,
        world: &mut World<'_>,
        (wonder, owner): (u32, u8),
    ) {
        let player = computer.player;
        let enemy = super::defense::random_hostile(world, player);
        let Some(unit) = world.unit(wonder).copied() else { return };
        let tile = tile16(world, &unit);
        let by_water = super::towns::unit_town_near_water(world, &unit);
        let (found, count) = eligible(world, player, by_water.unwrap_or(false));
        let needed = u32::from(world.wonders_needed());
        // A unit no wonder (the key's) takes every eligible sub-group (0047283e clears its
        // wonder byte, which also stops the line below).
        let a_wonder = is_wonder(world, wonder);
        let taken = if a_wonder && team_wonders(world, owner) < needed {
            self.wonder_share(world, DEFEND_SHARES, (by_water.is_some(), count))
        } else {
            count
        };
        let task = WonderTask { kind: DEFEND_KIND, mode: 2, tile, wonder, enemy };
        Self::retask(world, player, &found[..taken], task);
        // With nobody hostile the pick names the world's player (`DAT_00918374`, 0047d99a).
        let given =
            super::attack_group::Task::active(enemy, (task.kind, task.mode), tile, Some(wonder));
        let _ = self.create_attack_group(computer, world, given, 1);
        // A wonder's owner hears that it is defended (`FUN_00484eb3(0x2f44, 15000)`, on the
        // owner's machine, unless the options' flag `+0x409` is set).
        if a_wonder && !world.scenario_game() && world.is_human(owner) {
            world.say_to(player, owner, WONDER_DEFENCE_LINE, super::chat::ANSWER_MS);
        }
        assert!(taken <= count, "a share of the eligible");
        assert!(computer.player == player, "the same player");
    }

    /// `AttackEnemyWonder_00472427`: the task kind 12, mode 3, active, at the wonder, against
    /// its owner. When the owner's team holds the wonders victory needs, the player marks an
    /// enemy team winning (`+0x61`), every eligible sub-group takes the task and five groups are
    /// made; otherwise a share takes it and one group. Each group is made as the launcher makes
    /// an attack (`CreateAttackGroup_00450f36(task, 0)`), each sub-group taking the task as it is
    /// made.
    pub(super) fn attack_wonder(
        &self,
        computer: &mut Computer,
        world: &mut World<'_>,
        (wonder, owner): (u32, u8),
    ) {
        let player = computer.player;
        let Some(unit) = world.unit(wonder).copied() else { return };
        let tile = tile16(world, &unit);
        let by_water = super::towns::unit_town_near_water(world, &unit);
        let (found, count) = eligible(world, player, by_water.unwrap_or(false));
        let a_wonder = is_wonder(world, wonder);
        let holding = u32::from(world.wonders_needed()) <= team_wonders(world, owner);
        // Holding, or the unit no wonder (the attack-player key's), marks the team winning and
        // takes every eligible sub-group (00472427: `needed <= held || !wonder`).
        let winning = holding || !a_wonder;
        let taken = if winning {
            world.combat.wonders.flags[usize::from(player)].winning = true;
            count
        } else {
            self.wonder_share(world, ATTACK_SHARES, (by_water.is_some(), count))
        };
        let (kind, mode, enemy) = (ATTACK_KIND, ATTACK_MODE, owner);
        let task = WonderTask { kind, mode, tile, wonder, enemy };
        Self::retask(world, player, &found[..taken], task);
        let made = if a_wonder && holding { WINNING_GROUPS } else { 1 };
        for _ in 0..made {
            self.attack_group_at(computer, world, task, owner);
        }
        // A wonder's attack, with no check timed yet, is told to the wonder's owner and, with a
        // team marked winning, to each person friendly to the owner (that person's stance word
        // toward it zero, 004727cf to 004727f9): `FUN_00484eb3(12000, 15000)`. The options' flag
        // `+0x409`, `DAT_00918819`, a scenario's game, stops it.
        let unchecked = world.combat.wonders.flags[usize::from(player)].check_ms.is_none();
        let tells = a_wonder && unchecked && !world.scenario_game();
        if tells {
            let marked = world.combat.wonders.flags[usize::from(player)].winning;
            for person in 1..world.players_in_use() {
                let friend = marked && !world.at_war(person, owner);
                if world.is_human(person) && (person == owner || friend) {
                    world.say_to(player, person, WONDER_ATTACK_LINE, super::chat::ANSWER_MS);
                }
            }
        }
        assert!(taken <= count, "a share of the eligible");
        assert!(!winning || world.combat.wonders.flags[usize::from(player)].winning, "marked");
    }

    /// One attack group at the wonder (`CreateAttackGroup_00450f36(task, 0)`,
    /// `computer::attack_group`), its task naming the wonder's `owner`.
    fn attack_group_at(
        &self,
        computer: &mut Computer,
        world: &mut World<'_>,
        task: WonderTask,
        owner: u8,
    ) -> bool {
        let kind = (task.kind, task.mode);
        let given = super::attack_group::Task::active(owner, kind, task.tile, Some(task.wonder));
        let made = self.create_attack_group(computer, world, given, 0);
        assert!(made.is_none_or(|slot| slot < groups::GROUPS_MAX), "a slot");
        assert!(owner != computer.player, "an enemy's wonder");
        made.is_some()
    }

    /// `CheckEnemyWonders_00472120`, run by the combat manager while an enemy team is marked
    /// winning: the hostile players' teams (each once, in slot order) are walked from the last
    /// for one holding the wonders to win (`HasEnoughWonders` 0052c3a0); with none the mark and
    /// the check's time are cleared. With one, once the check's time has come, its members'
    /// wonders (members from the last to join, each one's in its list's order, a foundation
    /// among them) are shuffled
    /// (`random_shuffle`, 004738af) and the first attacked; the next check is 150 s on.
    pub(super) fn check_enemy_wonders(
        &self,
        computer: &mut Computer,
        world: &mut World<'_>,
        now: u32,
    ) {
        let player = computer.player;
        let mut teams = [0u16; PLAYER_COUNT_MAX];
        let mut team_count = 0usize;
        for other in 1..world.players_in_use() {
            // Out (`+0x467`): defeated, resigned or decided.
            let live = world.player(other).is_some() && !world.out(other);
            if !live || other == player || !world.at_war(player, other) {
                continue;
            }
            let team = world.team_index(other);
            if !teams[..team_count].contains(&team) {
                teams[team_count] = team;
                team_count += 1;
            }
        }
        let needed = u32::from(world.wonders_needed());
        let mut winner = None;
        for team in teams[..team_count].iter().rev() {
            let team = world.teams().all().get(usize::from(*team)).copied();
            let team = team.unwrap_or(crate::teams::Team::EMPTY);
            let members = team.mask();
            let held = world
                .units()
                .iter()
                .filter(|u| u.alive && u.wonder_listed && members >> u.owner & 1 == 1)
                .count();
            if members != 0 && needed != 0 && u32::try_from(held).unwrap_or(u32::MAX) >= needed {
                winner = Some(team);
                break;
            }
        }
        let flags = &mut world.combat.wonders.flags[usize::from(player)];
        flags.winning = winner.is_some();
        let Some(team) = winner else {
            flags.check_ms = None;
            return;
        };
        if !flags.check_ms.is_some_and(|at| now >= at) {
            return;
        }
        let (mut wonders, found) = wonders_of(world, &team);
        if found == 0 {
            // Nothing to attack empties the times too (00472404).
            world.combat.wonders.flags[usize::from(player)].check_ms = None;
            return;
        }
        super::selector::shuffle(world, &mut wonders[..found]);
        self.attack_wonder(computer, world, wonders[0]);
        world.combat.wonders.flags[usize::from(player)].check_ms =
            Some(now.saturating_add(CHECK_MS));
        assert!(found <= wonders.len(), "bounded");
        assert!(world.combat.wonders.flags[usize::from(player)].check_ms.is_some(), "timed again");
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::cast_possible_truncation, reason = "test counts and seeds are small")]
    extern crate std;
    use super::*;
    use crate::computer::groups::Mission;
    use crate::computer::intelligence::LAND;
    use crate::computer::{ATTRIBUTE_COUNT, Attribute, Roster};
    use crate::world::tests::Fixture;
    use std::vec::Vec;

    /// The watch round-trips through its words, and words no watch makes are refused.
    #[test]
    fn the_watch_round_trips() {
        let mut watch = Watch::EMPTY;
        watch.notices[0] = 41;
        watch.count = 1;
        watch.flags[3] = Flags { pending: true, winning: true, check_ms: Some(150_000) };
        let mut words = [0u32; WATCH_WORDS];
        let mut at = 0usize;
        watch.visit(&mut |w| {
            words[at] = w;
            at += 1;
        });
        assert_eq!(at, WATCH_WORDS, "every word");
        let mut read = 0usize;
        let mut next = || {
            read += 1;
            words.get(read - 1).copied()
        };
        assert_eq!(Watch::read(&mut next), Some(watch), "the same back");
        words[2] = 7;
        let mut read = 0usize;
        let mut next = || {
            read += 1;
            words.get(read - 1).copied()
        };
        assert_eq!(Watch::read(&mut next), None, "a notice past the count");
    }

    /// The wonders to choose among come by member, the last to join first (00472120), whatever
    /// their slots or when the wonders were made.
    #[test]
    fn a_team_s_wonders_come_from_its_last_member() {
        let mut fixture = Fixture::sized(32);
        fixture.players = 4;
        fixture.sets = std::vec![[0u64; crate::effects::SET_WORDS]; 133];
        fixture.sets[132][0] = 1 << 4;
        let mut world = fixture.world(7);
        let [first, second, third] =
            [1u8, 2, 3].map(|owner| world.spawn(owner, 4, 30.5, 30.5, None).unwrap());
        for (order, wanted) in
            [([2, 3, 1], [first, third, second]), ([3, 1, 2], [second, first, third])]
        {
            let mut team = crate::teams::Team::EMPTY;
            order.into_iter().for_each(|member| team.add(member));
            let wanted = wanted.map(|id| (id, world.unit(id).unwrap().owner));
            let (wonders, found) = wonders_of(&world, &team);
            assert_eq!(wonders[..found], wanted, "joined as {order:?}");
            // One fallen stays on its owner's list, and in the draw, until it is deleted.
            let at = world.index_of(wanted[1].0).unwrap();
            (world.unit_mut(at).alive, world.unit_mut(at).hit_points) = (false, 0);
            let (wonders, found) = wonders_of(&world, &team);
            assert_eq!(wonders[..found], wanted, "the fallen one too");
        }
    }

    /// Player 2 gains a wonder with victory allowed and one wonder needed: the notice is posted
    /// (none without victory), and player 1, at war with it, marks the launcher's target, marks
    /// an enemy team winning (it holds the one wonder needed), times the next check 150 s on,
    /// and sends its soldiers at the wonder, their sub-group active on it.
    #[test]
    fn an_enemy_wonder_is_attacked() {
        let mut fixture = Fixture::sized(32);
        fixture.players = 3;
        // A fighter the selector can pick (a unit kind, its tech available).
        (fixture.classes[1].tech_id, fixture.classes[1].unit_kind) = (9000, 1);
        let mut world = fixture.world(7);
        world.set_war(1, 2, true);
        world.set_war(2, 1, true);
        world.set_wonders_needed(1);
        let wonder = world.spawn(2, 4, 38.5, 38.5, None).unwrap();
        let index = world.index_of(wonder).unwrap();
        (world.unit_mut(index).wonder_since, world.unit_mut(index).wonder_listed) = (1, true);
        for x in [28.5, 29.5, 30.5] {
            world.spawn(1, 1, x, 30.5, None).unwrap();
        }
        assert!(!world.post_wonder_notice(wonder), "no victory, no notice");
        world.set_conquest(true);
        assert!(world.post_wonder_notice(wonder), "posted");
        let mut attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        attributes[13] = Attribute { first: 80, second: 80, third: 0.0 };
        let roster = Roster { citizen: 2, town_center: 4, ..Roster::default() };
        let mut computers = Computers::new(&world, 1 << 1, &attributes, roster, Difficulty::Medium);
        computers.start(&mut world);
        // The land favorite the selector fills the group with (class 1, which the candidate
        // lists leave out as the priest's id).
        world.computer_state.players[1].as_mut().expect("a computer player").favorite = Some(1);
        assert_eq!(computers.take_wonder_notices(&mut world), 1, "player 1 answers");
        assert_eq!(world.combat.wonders.count, 0, "taken");
        let flags = world.combat.wonders.flags[1];
        assert!(flags.pending && flags.winning, "the launcher's target, and a winning team");
        let now = world.now_milliseconds();
        assert_eq!(flags.check_ms, Some(now + CHECK_MS), "the next check");
        let group = world.groups.of(1).iter().find(|g| g.mission.is_some()).expect("a group");
        assert_eq!((group.mission, group.enemy), (Some(Mission::Attack), 2));
        let land = world.groups.sub((1, world.groups.first(1), LAND));
        assert!(land.active && land.target == Some(wonder), "at the wonder");
        assert_eq!(land.mode, ATTACK_MODE, "mode 3");
    }

    /// The share is drawn for difficulties 0 to 2 alone: a trigger's other number takes none and
    /// draws nothing (004725e1, 004729e3).
    #[test]
    fn an_unnamed_difficulty_sends_no_share() {
        let mut fixture = Fixture::sized(32);
        let mut world = fixture.world(7);
        let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        for (difficulty, draws) in [(Difficulty::Hard, true), (Difficulty::Other, false)] {
            let computers =
                Computers::new(&world, 1 << 1, &attributes, Roster::default(), difficulty);
            let before = world.random_state();
            let taken = computers.wonder_share(&mut world, ATTACK_SHARES, (true, 8));
            assert_eq!(world.random_state() != before, draws, "{difficulty:?} draws");
            assert_eq!(taken > 0, draws, "{difficulty:?} sends");
        }
    }

    /// A notice is answered where it is posted once the computer players lend their kit
    /// (`World::answer_wonders`), as slot 53 runs inside the gain: not while one of them
    /// thinks, nor before the kit is lent, when it waits for their step.
    #[test]
    fn a_wonder_is_answered_where_it_is_gained() {
        let mut fixture = Fixture::sized(32);
        fixture.players = 3;
        (fixture.classes[1].tech_id, fixture.classes[1].unit_kind) = (9000, 1);
        let mut world = fixture.world(7);
        world.set_war(1, 2, true);
        world.set_war(2, 1, true);
        world.set_wonders_needed(1);
        world.set_conquest(true);
        let wonder = world.spawn(2, 4, 38.5, 38.5, None).unwrap();
        let index = world.index_of(wonder).unwrap();
        (world.unit_mut(index).wonder_since, world.unit_mut(index).wonder_listed) = (1, true);
        for x in [28.5, 29.5, 30.5] {
            world.spawn(1, 1, x, 30.5, None).unwrap();
        }
        assert!(world.post_wonder_notice(wonder), "posted");
        assert_eq!(world.answer_wonders(), 0, "no kit lent yet");
        assert!(world.combat.wonders.pending(), "it waits for the step");
        let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        let roster = Roster { citizen: 2, town_center: 4, ..Roster::default() };
        let computers = Computers::new(&world, 1 << 1, &attributes, roster, Difficulty::Medium);
        computers.start(&mut world);
        assert!(world.answer_kit.is_some(), "lent at the start");
        world.thinking = true;
        assert_eq!(world.answer_wonders(), 0, "not while a computer player thinks");
        world.thinking = false;
        let before = world.random_state();
        assert_eq!(world.answer_wonders(), 1, "player 1 answers there and then");
        assert_ne!(world.random_state(), before, "its draws made");
        assert!(!world.combat.wonders.pending(), "answered");
        assert!(world.combat.wonders.flags[1].pending, "the launcher's target marked");
    }

    /// The wonder may call the submarines' sub-group (type 6) wherever its town lies, and the
    /// ships' (type 1, the parted ones' too) only for a town by water (00473b26); a sub-group
    /// with only open slots is called like any other, since the walk of the vector (00473ad9)
    /// asks nothing of its units.
    #[test]
    fn submarines_answer_a_wonder_inland() {
        let mut fixture = Fixture::sized(32);
        let world = fixture.world(7);
        world.groups.group_mut(1, 0).mission = Some(Mission::Defend);
        for place in [SEA, groups::SUBMARINE] {
            let sub = groups::SubGroup::crew(groups::Head::EMPTY, 1);
            world.groups.put((1, 0, place), &sub);
        }
        // The parted ships stand last in the vector, and land's is still all slots to fill.
        let parted = groups::Head { ordinal: 1, ..groups::Head::EMPTY };
        world.groups.put((1, 0, groups::SEA_SPLIT), &groups::SubGroup::crew(parted, 1));
        let asking = groups::SubGroup::asking(groups::Head::EMPTY, &[], &[1, 1]);
        world.groups.put((1, 0, LAND), &asking);
        let place = |by_water: bool| {
            let (found, count) = eligible(&world, 1, by_water);
            found[..count].iter().map(|f| usize::from(f.1)).collect::<Vec<usize>>()
        };
        assert_eq!(place(false), [groups::SUBMARINE, LAND], "inland");
        let by_water = [groups::SEA_SPLIT, groups::SUBMARINE, SEA, LAND];
        assert_eq!(place(true), by_water, "by water, from the back");
    }

    /// The persons told of an attack on player 2's wonder by computer player 1: its owner and
    /// player 3 while the owner's friend, though at war with the attacker, but not while the
    /// attacker's friend at war with the owner; and the owner alone with no team marked winning.
    #[test]
    fn a_wonder_s_owner_and_its_friends_hear_of_the_attack() {
        for (needed, foe, told) in [(1, 1, &[2u8, 3][..]), (1, 2, &[2][..]), (2, 1, &[2][..])] {
            let mut fixture = Fixture::sized(32);
            fixture.players = 4;
            fixture.sets = std::vec![[0u64; crate::effects::SET_WORDS]; 133];
            fixture.sets[132][0] = 1 << 4;
            let mut world = fixture.world(7);
            // Everyone starts at war; player 3 makes peace with the one who is not its foe.
            world.set_war(3, 3 - foe, false);
            world.set_war(3 - foe, 3, false);
            assert!(world.at_war(3, foe) && world.at_war(1, 2), "the sides");
            world.set_wonders_needed(needed);
            let wonder = world.spawn(2, 4, 38.5, 38.5, None).unwrap();
            let index = world.index_of(wonder).unwrap();
            (world.unit_mut(index).wonder_since, world.unit_mut(index).wonder_listed) = (1, true);
            let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
            let roster = Roster { citizen: 2, town_center: 4, ..Roster::default() };
            let computers = Computers::new(&world, 1 << 1, &attributes, roster, Difficulty::Medium);
            computers.start(&mut world);
            let mut computer = world.computer_state.players[1].expect("a computer player");
            computers.attack_wonder(&mut computer, &mut world, (wonder, 2));
            assert_eq!(world.combat.wonders.flags[1].winning, needed == 1, "marked");
            let (lines, _) = world.alerts.computer_lines_since(0);
            let viewers: Vec<u8> = lines
                .filter(|l| l.message == WONDER_ATTACK_LINE && l.speaker == 1)
                .map(|l| l.viewer)
                .collect();
            assert_eq!(viewers, told, "{needed} needed, 3 at war with {foe}");
        }
    }

    /// Of a player's soldiers the most valued is one standing where its influence cell holds
    /// the most of their owner's (`FUN_004446ef` added to each score), and of those alike the
    /// first on the player's list (`+0x450`), not the first made.
    #[test]
    fn the_most_valued_stands_among_its_own() {
        let mut fixture = Fixture::sized(32);
        fixture.players = 3;
        let at = fixture.techs.partition_point(|t| t.id < 9901);
        fixture.techs.insert(at, crate::techs::Tech { id: 9901, ..Default::default() });
        (fixture.classes[1].tech_id, fixture.classes[1].threat_value) = (9901, 7);
        let mut world = fixture.world(7);
        let alone = world.spawn_with_id(2, 1, (40.5, 40.5), None, 2 << 24 | 5).unwrap();
        assert_eq!(most_valued(&world, 2), Some(alone), "the only one");
        let first = world.spawn_with_id(2, 1, (29.5, 29.5), None, 2 << 24 | 6).unwrap();
        world.spawn_with_id(2, 1, (30.5, 29.5), None, 2 << 24 | 7).unwrap();
        assert_eq!(most_valued(&world, 2), Some(first), "two stand in its cell");
        // Serial 133 shares serial 5's bucket, so its unit comes right after the loner, ahead
        // of the two, whose cell it joins.
        let crowd = world.spawn_with_id(2, 1, (31.5, 29.5), None, 2 << 24 | 133).unwrap();
        assert_eq!(most_valued(&world, 2), Some(crowd), "the first on the list");
        let at = world.index_of(crowd).unwrap();
        (world.unit_mut(at).alive, world.unit_mut(at).hit_points) = (false, 0);
        assert_eq!(most_valued(&world, 2), Some(crowd), "fallen, until it is deleted");
    }

    /// A wonder and a soldier given away while the tick runs are on their old owner's list until
    /// its end (`DeleteQueuedUnits` 0055f947), so they are still its team's wonder and its most
    /// valued unit, and not yet the new owner's.
    #[test]
    fn a_unit_given_away_is_its_old_owner_s_until_the_tick_ends() {
        let mut fixture = Fixture::sized(32);
        fixture.players = 4;
        fixture.sets = std::vec![[0u64; crate::effects::SET_WORDS]; 133];
        fixture.sets[132][0] = 1 << 4;
        let at = fixture.techs.partition_point(|t| t.id < 9901);
        fixture.techs.insert(at, crate::techs::Tech { id: 9901, ..Default::default() });
        fixture.classes[1].tech_id = 9901;
        let mut world = fixture.world(7);
        let wonder = world.spawn(2, 4, 30.5, 30.5, None).unwrap();
        let soldier = world.spawn(2, 1, 40.5, 40.5, None).unwrap();
        let [wonder, soldier] = [wonder, soldier].map(|id| world.index_of(id).unwrap());
        world.added.ticking = true;
        world.set_owner(wonder, 3);
        world.set_owner(soldier, 3);
        let id = |world: &World<'_>, index: u32| world.units()[crate::map::index(index)].id;
        let held = |world: &World<'_>, player: u8| {
            let mut team = crate::teams::Team::EMPTY;
            team.add(player);
            let (wonders, found) = wonders_of(world, &team);
            (wonders[..found].to_vec(), most_valued(world, player))
        };
        let (given, sent) = (id(&world, wonder), id(&world, soldier));
        assert_eq!(held(&world, 2), (std::vec![(given, 2)], Some(sent)), "the old owner's");
        assert_eq!(held(&world, 3), (std::vec![], None), "not the new one's yet");
        world.added.ticking = false;
        world.flush_additions();
        assert_eq!(held(&world, 2), (std::vec![], None), "gone");
        assert_eq!(held(&world, 3), (std::vec![(given, 3)], Some(sent)), "the new owner's");
    }

    /// The attack-player key from player 2 (`EEMAttackPlayers`, `FUN_005346e4`): player 1, a
    /// computer player hostile to it, attacks player 2's most valued unit, its town center (a
    /// building scores 5000 over a soldier's 10), and its re-supply time is halved.
    #[test]
    fn the_attack_player_key_sends_the_enemies() {
        let mut fixture = Fixture::sized(32);
        fixture.players = 3;
        // The scored units need a tech (`GetTechTreeNode`), which the fixture's classes lack.
        for (class, id) in [(1usize, 9901), (4, 9904)] {
            let at = fixture.techs.partition_point(|t| t.id < id);
            fixture.techs.insert(at, crate::techs::Tech { id, ..Default::default() });
            fixture.classes[class].tech_id = id;
        }
        fixture.classes[1].unit_kind = 1;
        // A building's unit class (2, `EEUCBuilding`), standing still.
        (fixture.classes[4].unit_class, fixture.classes[4].maximum_velocity) = (2, 0.0);
        assert!(crate::units::is_building(&fixture.classes[4]), "a town center builds");
        let mut world = fixture.world(7);
        world.set_war(1, 2, true);
        world.set_war(2, 1, true);
        world.spawn(2, 1, 40.5, 40.5, None).unwrap();
        let town_center = world.spawn(2, 4, 38.5, 38.5, None).unwrap();
        for x in [28.5, 29.5, 30.5] {
            world.spawn(1, 1, x, 30.5, None).unwrap();
        }
        assert_eq!(most_valued(&world, 2), Some(town_center), "the building");
        let mut attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        attributes[13] = Attribute { first: 80, second: 80, third: 0.0 };
        let roster = Roster { citizen: 2, town_center: 4, ..Roster::default() };
        let mut computers = Computers::new(&world, 1 << 1, &attributes, roster, Difficulty::Medium);
        computers.start(&mut world);
        // The land favorite the selector fills the group with (class 1, which the candidate
        // lists leave out as the priest's id).
        world.computer_state.players[1].as_mut().expect("a computer player").favorite = Some(1);
        let timed = world.computer_state.players[1].unwrap().replenish_ms;
        let kept = super::super::aid::Package { ally: 1, expiry_ms: 9_001, ..Default::default() };
        world.aid[1][2] = kept;
        assert!(world.post_attack_players(2, false), "posted");
        assert_eq!(computers.take_wonder_notices(&mut world), 0, "no wonder");
        assert_eq!(world.combat.wonders.call_count, 0, "taken");
        assert_eq!(
            world.groups.sub((1, world.groups.first(1), LAND)).target,
            Some(town_center),
            "at the town center"
        );
        let after = world.computer_state.players[1].unwrap().replenish_ms;
        assert!(timed == u32::MAX && after == u32::MAX || after == timed >> 1, "halved");
        assert_eq!(world.aid[1][2].expiry_ms, 4_500, "a package's expiry too");
    }

    /// The watch's words.
    fn words_of(watch: &Watch) -> Vec<u32> {
        let mut words = Vec::new();
        watch.visit(&mut |w| words.push(w));
        words
    }

    /// The watch `words` reads as.
    fn read_words(words: &[u32]) -> Option<Watch> {
        let mut at = 0usize;
        let mut next = || {
            at += 1;
            words.get(at - 1).copied()
        };
        Watch::read(&mut next)
    }

    /// Seeded watches (notices, keys and every player's flags, whatever they hold) round-trip
    /// through their fixed number of words; seeded words either read as the watch that writes
    /// them or are refused, a count past the bound, a key or notice beyond its count, a flag
    /// word above 3, or a time with no timer among them; and a short run of words never reads.
    #[test]
    fn seeded_watches_round_trip_and_bad_words_are_refused() {
        let mut rng = crate::seeded::Seeded::new(0xd0e5);
        for _ in 0..200 {
            let mut watch = Watch::EMPTY;
            watch.count = rng.below(NOTICES_MAX as u32 + 1) as u8;
            for at in 0..usize::from(watch.count) {
                watch.notices[at] = 1 + rng.below(1 << 20);
            }
            watch.call_count = rng.below(NOTICES_MAX as u32 + 1) as u8;
            for at in 0..usize::from(watch.call_count) {
                watch.calls[at] = rng.below(256) as u8;
            }
            for flags in &mut watch.flags {
                *flags = Flags {
                    pending: rng.below(2) == 1,
                    winning: rng.below(2) == 1,
                    check_ms: (rng.below(2) == 1).then(|| rng.below(1 << 24)),
                };
            }
            let words = words_of(&watch);
            assert_eq!(words.len(), WATCH_WORDS);
            assert_eq!(read_words(&words), Some(watch));
            assert_eq!(watch.any(), watch != Watch::EMPTY);
            assert_eq!(read_words(&words[..words.len() - 1]), None, "a word short");
        }
        assert!(!Watch::EMPTY.any());
        let empty = words_of(&Watch::EMPTY);
        assert!(empty.iter().all(|w| *w == 0), "an empty watch is zeros");
        for (at, value, why) in [
            (0usize, NOTICES_MAX as u32 + 1, "too many notices"),
            (1 + NOTICES_MAX, NOTICES_MAX as u32 + 1, "too many keys"),
            (1, 5, "a notice past the count"),
            (2 + NOTICES_MAX, 300, "a key too big for a byte"),
            (2 + 2 * NOTICES_MAX, 4, "flag bits"),
            (3 + 2 * NOTICES_MAX, 2, "a timer flag"),
            (4 + 2 * NOTICES_MAX, 9, "a time with no timer"),
        ] {
            let mut bad = empty.clone();
            bad[at] = value;
            assert_eq!(read_words(&bad), None, "{why}");
        }
        let mut timer = empty.clone();
        timer[3 + 2 * NOTICES_MAX] = 1;
        timer[4 + 2 * NOTICES_MAX] = 9;
        assert!(read_words(&timer).is_some_and(|w| w.flags[0].check_ms == Some(9)));
    }

    /// Notices and keys are posted in order up to their bounds and refused past them, without
    /// changing what was posted; a notice needs conquest victory, a key a player of the game;
    /// the defend flag rides in the key's high bit.
    #[test]
    #[should_panic(expected = "the wonders to answer are full: 8, 8 fit")]
    fn notices_and_keys_are_bounded_and_ordered() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(1);
        assert!(!world.post_wonder_notice(5), "no victory by conquest, no notice");
        assert_eq!(world.combat.wonders, Watch::EMPTY);
        world.conquest = true;
        for id in 1..=NOTICES_MAX as u32 {
            assert!(world.post_wonder_notice(id));
        }
        let full = world.combat.wonders;
        assert_eq!(full.notices[..], [1, 2, 3, 4, 5, 6, 7, 8][..NOTICES_MAX]);
        assert!(!world.post_attack_players(PLAYER_COUNT_MAX as u8, false), "no such player");
        assert!(world.post_attack_players(2, true));
        assert!(world.post_attack_players(3, false));
        assert_eq!(world.combat.wonders.calls[..2], [2 | 0x80, 3]);
        assert_eq!(world.combat.wonders.call_count, 2);
        for _ in 2..NOTICES_MAX {
            assert!(world.post_attack_players(1, false));
        }
        assert_eq!(usize::from(world.combat.wonders.call_count), NOTICES_MAX);
        world.post_wonder_notice(99);
    }
}
