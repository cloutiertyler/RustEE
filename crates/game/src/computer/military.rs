//! The computer players' military (`notes/computer_players.md` 5): soldiers asked for by the
//! personnel manager, and attacks when the attack timer runs out.

use super::{Computer, Computers};
use crate::scalar::X87;
use crate::world::World;

/// Unit classes a favorite is never drawn from (`EEAIFOFavoriteUnitScreener` 0042d4a1 and its
/// land screen 0042d833): unit classes 6 and 22, and the transports (0x10 to 0x12, 0x1d);
/// limited units (kind 27); the AI-undesirable unit sets 115 to 117.
const NEVER_CLASSES: [i32; 6] = [6, 22, 0x10, 0x11, 0x12, 0x1d];
const LIMITED_KIND: i32 = 27;
/// The tech kind of the upgrade lines a new epoch researches for a computer player (kind 7).
pub(super) const UPGRADE_LINE_KIND: i32 = 7;
const LAND_SET: i32 = 115;
const SEA_SET: i32 = 116;
const AIR_SET: i32 = 117;
/// What the type screens refuse: the mines' family (`+0x4c4` 0x16), the healers' set (129),
/// the priests' unit classes, and unit kinds (the specialized 3, siege 0x10 and 0x14, 0x1c and
/// 0x1e; the anti-aircraft 0xd but for the air).
const MINE_FAMILY: i32 = 0x16;
const HEALERS: i32 = 129;
const PRIEST_CLASSES: [i32; 3] = [0xd, 0xe, 0x1a];
const UNWANTED_KINDS: [i32; 5] = [3, 0x10, 0x14, 0x1c, 0x1e];
const ANTI_AIR_KIND: i32 = 0xd;
/// The land units' unit class (`EEUCLand`, `dbobjects` 0x120).
#[cfg(test)]
const LAND: i32 = 5;

/// Whether `player` can train `class` now: its tech is available.
pub(super) fn trainable(world: &World<'_>, player: u8, class: u16) -> bool {
    let Some(kind) = world.rules.classes.get(usize::from(class)) else { return false };
    let available = crate::techs::find(world.rules.techs, kind.tech_id)
        .is_some_and(|t| world.available(player, t));
    assert!(usize::from(class) < world.rules.classes.len(), "a class of the rules");
    assert!(!available || kind.tech_id != 0 || kind.present, "a class with a tech");
    available
}

/// Whether the favorite screen of movement type `type_` passes `class`
/// (`IsAcceptableAirUnitClass_0042d629`, the sea's 0042d732, the land's 0042d833, each after
/// 0042d4a1's own), read in the decompilation: it moves and attacks, is no limited unit, casts no
/// power (`class+0x61f`), converts nobody (`+0x484`), heals nobody (`+0x624`, set 129), is no
/// transport nor of family 0x16, and its unit kind is none of 3, 0x10, 0x14, 0x1c and 0x1e (the
/// sea's and the land's 0xd too, the land's 1); the air and the sea refuse the priests' unit
/// classes (0xd, 0xe, 0x1a), and the air ammunition 7. Last the type's undesirable set (115 land,
/// 116 sea, 117 air), a helicopter among the land's held to the air's too.
pub(super) fn screened(world: &World<'_>, class: u16, type_: usize) -> bool {
    use super::intelligence::{AIR, LAND as LAND_TYPE, SEA};
    let Some(kind) = world.rules.classes.get(usize::from(class)) else { return false };
    let in_set = |set: i32| world.rules.catalog.in_set(set, class);
    let excluded = NEVER_CLASSES.contains(&kind.unit_class)
        || kind.maximum_velocity == 0.0
        || kind.attack <= 0.0
        || kind.unit_kind == LIMITED_KIND
        || kind.casts_powers
        || kind.conversion_chance != 0.0
        || kind.family == MINE_FAMILY
        || UNWANTED_KINDS.contains(&kind.unit_kind)
        || (type_ != AIR && kind.unit_kind == ANTI_AIR_KIND)
        || (type_ == LAND_TYPE && kind.unit_kind == 1)
        || (type_ != LAND_TYPE && PRIEST_CLASSES.contains(&kind.unit_class))
        || (type_ == AIR && kind.ammo_type == 7)
        || in_set(HEALERS);
    let set = match type_ {
        AIR => AIR_SET,
        SEA => SEA_SET,
        _ => LAND_SET,
    };
    let helicopter = super::claim::HELICOPTER_CLASSES.contains(&kind.unit_class);
    let passes =
        !excluded && !in_set(set) && !(type_ == LAND_TYPE && helicopter && in_set(AIR_SET));
    assert!(usize::from(class) < world.rules.classes.len(), "a class of the rules");
    assert!(!passes || kind.unit_kind != LIMITED_KIND, "never a limited unit");
    passes
}

/// The favorite screen's tech test (`EEAIFOFavoriteUnitScreener::IsAcceptable` 0042d4a1): the
/// class's tech neither obsolete (node slot 2) nor disabled (`node+0x1e`); its first producer a
/// class with a tech; and when that tech is obsolete, the player still holds a unit of it
/// (`FindClassEntry_0048f8af`: the entry's `+0x10` is its unit list's count, the list at `+0xc`
/// that `FUN_0048bf4f` and `FUN_0048ea2e` walk as `+0xc .. +0xc + count`). The screen
/// never asks whether the tech can be had now: a ship is a favorite before the Dock that
/// trains it stands, and asking for one queues the Dock (`notes/computer_players.md` 3.3.8).
pub(super) fn favorite_open(world: &World<'_>, player: u8, tech: &crate::techs::Tech) -> bool {
    let open = |t: &crate::techs::Tech| {
        !world.tech_obsolete(player, t.id) && !world.tech_disabled(player, t.id)
    };
    // An editor-only tech is no exception: its disabled bit alone closes it (`disabled_at`), and
    // a file whose disabled list leaves it out opens it (`ApplyStoredDisabled` 005bb959).
    if !open(tech) {
        return false;
    }
    // With no producer listed the record's last producer is asked for (`VectorAtOrDefault`
    // 0042e31f), 0 in every such record. A producer with no class or no tech refuses the class.
    let producers = &tech.producers[..usize::from(tech.producer_count)];
    let producer = u16::try_from(producers.first().copied().unwrap_or(0)).ok();
    let Some((producer, class)) =
        producer.and_then(|p| world.class(p).filter(|c| c.present).map(|c| (p, c)))
    else {
        return false;
    };
    let Some(producer_tech) = crate::techs::find(world.rules.techs, class.tech_id) else {
        return false;
    };
    // 0042d5c1 reads the class's own disabled byte again, so a disabled producer does not count.
    let retired = world.tech_obsolete(player, producer_tech.id);
    let held = || world.gained_units(player).any(|u| u.class == producer);
    assert!(tech.producer_count as usize <= crate::techs::PRODUCERS_MAX, "bounded producers");
    assert!(usize::from(producer) < world.rules.classes.len(), "a class of the rules");
    !retired || held()
}

/// The favorites a computer player is made with (`Initialize` 00431697: `+0xba8` the Clubman,
/// `+0xbac` the Stone Frigate, `+0xbb0` the Sopwith Camel), which stand until a pick finds a
/// class; `None` where the rules hold no such class.
pub(super) fn first_favorites(world: &World<'_>) -> [Option<u16>; 3] {
    const FIRST: [u16; 3] = [20, 242, 72];
    let classes = world.rules.classes;
    let first = FIRST.map(|c| classes.get(usize::from(c)).is_some_and(|k| k.present).then_some(c));
    assert!(first.iter().flatten().all(|c| usize::from(*c) < classes.len()), "of the rules");
    assert!(first.iter().flatten().all(|c| *c != 0), "a class");
    first
}

/// The land, sea and air favorites drawn again for `epoch`, in that order, as a new epoch
/// re-draws them (`RefreshForNewEpoch` 0043d330: 00430492, 004305bd, 00430367). A pick that
/// finds no class leaves the field as it was.
pub(super) fn redraw_favorites(world: &mut World<'_>, computer: &mut Computer, epoch: u8) {
    use super::intelligence::{AIR, LAND as LAND_TYPE, SEA};
    let player = computer.player;
    let [land, sea, air] = first_favorites(world);
    computer.favorite =
        draw_favorite(world, player, epoch, LAND_TYPE).or(computer.favorite).or(land);
    computer.sea_favorite =
        draw_favorite(world, player, epoch, SEA).or(computer.sea_favorite).or(sea);
    computer.air_favorite =
        draw_favorite(world, player, epoch, AIR).or(computer.air_favorite).or(air);
    computer.favorite_epoch = epoch;
    assert!(
        computer.favorite.is_none_or(|f| usize::from(f) < world.rules.classes.len()),
        "a class of the rules"
    );
    assert!(computer.player != 0, "the world has no favorites");
}

/// Draws `player`'s favorite of movement type `type_` for `epoch` (land `FUN_00430492`, sea
/// `FUN_004305bd`, air `FUN_00430367`; `notes/computer_players.md` 4.4): of the classes of the
/// type (`selector::flag_type`: a helicopter is an air favorite) and of exactly that epoch the
/// favorite screen accepts (it moves and attacks, its tech neither obsolete nor disabled
/// (`favorite_open`), none of the excluded kinds or sets; neither its price nor its hit points
/// are asked), grouped by unit kind in ascending order, one draw picks a kind and a second a class in it. `None`, and no draw, when none
/// passes.
pub(super) fn draw_favorite(
    world: &mut World<'_>,
    player: u8,
    epoch: u8,
    type_: usize,
) -> Option<u16> {
    let mut found = [(0i32, 0u16); crate::classes::CLASS_COUNT_MAX];
    let mut count = 0usize;
    for (index, class) in world.rules.classes.iter().enumerate() {
        let Ok(id) = u16::try_from(index) else { break };
        let tech = crate::techs::find(world.rules.techs, class.tech_id);
        let of_epoch = tech.is_some_and(|t| t.epoch == epoch && favorite_open(world, player, t));
        let excluded = !screened(world, id, type_);
        let typed = super::selector::flag_type(class) == Some(type_);
        // `ScreenUnitClasses` (00430205) makes no list for kind 0.
        let of_type = class.present && typed && class.unit_kind != 0;
        if of_type && of_epoch && !excluded && count < found.len() {
            found[count] = (class.unit_kind, id);
            count += 1;
        }
    }
    assert!(count <= crate::classes::CLASS_COUNT_MAX, "a class each at most");
    assert!(count <= world.rules.classes.len(), "of the rules' classes");
    let found = &mut found[..count];
    found.sort_unstable();
    let kinds = 1 + found.windows(2).filter(|w| w[0].0 != w[1].0).count();
    if found.is_empty() {
        return None;
    }
    let chosen = world.random_below(u32::try_from(kinds).expect("few"));
    let mut kind_index = 0u32;
    let mut first = 0usize;
    for (at, pair) in found.windows(2).enumerate() {
        if kind_index == chosen {
            break;
        }
        if pair[0].0 != pair[1].0 {
            kind_index += 1;
            first = at + 1;
        }
    }
    assert!(chosen < u32::try_from(kinds).expect("few"), "one of the kinds");
    assert!(first < found.len(), "inside the list");
    let kind = found[first].0;
    let members = found[first..].iter().take_while(|(k, _)| *k == kind).count();
    let pick = found[first + world.random_below(u32::try_from(members).expect("few")) as usize].1;
    assert!(members > 0, "a kind has members");
    let class = &world.rules.classes[usize::from(pick)];
    assert_eq!(super::selector::flag_type(class), Some(type_), "of the type");
    Some(pick)
}

/// The wonder of `enemy`'s team nearest `base` (`LaunchAttacks` 0046f4ff, disassembled at
/// 0046f84a..0046f8d7): the players from slot 1 who are not out (`+0x467`) and are on that
/// team (`GetTeamIndex` 0055701a, so every player when no team is formed), each
/// one's units in its list's order from the head (`+0x450`), those of a wonder's class, a
/// destroyed one too until it is deleted (no hit points are asked for, 0046f86b to 0046f898); the
/// squared distance from the base's integer tile to the unit's position (`FUN_004446ae`, on the
/// x87) is stored as an `f32` for the candidate and compared with the kept one's, computed
/// afresh and unrounded, so a candidate replaces it only when strictly nearer.
fn nearest_team_wonder(world: &World<'_>, base: (u32, u32), enemy: u8) -> Option<u32> {
    let team = world.team_index(enemy);
    // The differences and squares are exact in a double: an f32 position less a small integer.
    let squared = |unit: &crate::units::Unit| {
        let (dx, dy) =
            (f64::from(unit.x) - f64::from(base.0), f64::from(unit.y) - f64::from(base.1));
        dx * dx + dy * dy
    };
    let mut kept: Option<u32> = None;
    for player in 1..world.players_in_use() {
        // Every slot below the count holds a player there; one that is out is passed over.
        if world.player(player).is_none() || world.out(player) {
            continue;
        }
        if world.team_index(player) != team {
            continue;
        }
        for (class, unit) in world.listed_classes(player) {
            if !super::wonder_response::is_wonder_class(world, class) {
                continue;
            }
            #[allow(clippy::cast_possible_truncation, reason = "the candidate's fstp dword")]
            let candidate = f64::from(squared(unit) as f32);
            let nearer = kept.and_then(|id| world.unit(id)).is_none_or(|k| squared(k) > candidate);
            if nearer {
                kept = Some(unit.id);
            }
        }
    }
    assert!(kept.is_none_or(|id| world.unit(id).is_some()), "a unit of the world");
    assert!(enemy != 0, "an enemy's team");
    kept
}

/// Whether `unit` is a land fighter that can join an attack: a land class that attacks and is
/// not the citizen.
#[cfg(test)]
pub(super) fn fighter(world: &World<'_>, unit: &crate::units::Unit, citizen: u16) -> bool {
    let class = world.class_of(unit);
    let fights = class.unit_class == LAND && class.attack > 0.0 && unit.class != citizen;
    assert!(!fights || class.maximum_velocity >= 0.0, "a speed");
    assert!(!fights || unit.class != citizen, "never the citizen");
    fights
}

impl Computers<'_> {
    /// Each think (`EECPCombatManager::Update` 004720d8): the attack commander, the defence
    /// commander when its look is due, the personnel every 30 s, the attack launcher and, while
    /// an enemy team is marked winning, the wonder check, in that order.
    pub(super) fn military(&self, computer: &mut Computer, world: &mut World<'_>, now: u32) {
        assert!(computer.player != 0);
        // The attack commander's groups first (`FUN_004516c6`).
        self.update_groups(computer, world, now);
        let epoch = world.player(computer.player).map_or(0, |p| p.epoch);
        if epoch != computer.favorite_epoch {
            // The first pick, and an epoch that came without research (a trigger's): an epoch
            // researched in play refreshes as it completes (`computer::new_epoch`, 0043dcbf),
            // so the think finds it drawn. A new epoch first researches its kind-7 techs, the
            // upgrade lines, for nothing (`RefreshForNewEpoch` 0043d330); the first pick is no
            // new epoch: the start already researched them.
            if computer.favorite_epoch != u8::MAX {
                world.research_nodes(computer.player, epoch, Some(UPGRADE_LINE_KIND));
            }
            redraw_favorites(world, computer, epoch);
        }
        // Then the defence commander's look, before the personnel and the launcher.
        self.defense(computer, world, now);
        // The combat manager runs its personnel every 30 s whatever the plan (`Update`
        // 004720d8: activity 8, `+0x62`, is read only by `GatherUnits` 00456077).
        if now >= computer.personnel_ms {
            self.personnel_let_go(computer, world);
            // The requests past their expiry close their open slots first (`FUN_0048294d`).
            self.lapse_requests(computer, world, now);
            // Then the pooled transports with somebody aboard are sent to let them out.
            world.place_pooled_transports(computer.player);
            computer.personnel_ms = now + 30_000;
        }
        // The launcher (`LaunchAttacks` 0046f4ff) runs when the attack is due with the Attack
        // toggle on (`FUN_0043121e`), whatever the plan, and re-times the attack whether or not
        // a group was made; the later timer sets `+0xf05` (`SetNextAttackTime` 0043dd2f).
        // A wonder target pending (`+0x60`, `computer::wonder_response`) runs it whatever the
        // timer and the toggle, and takes the wonder branch instead.
        let attacking = world.ai_toggle(computer.player, crate::world::AI_ATTACK);
        let pending = world.combat.wonders.flags[usize::from(computer.player)].pending;
        // An unset base skips the launcher whole, its re-timing too (0046f5d8).
        let based = world.base_set(computer.player);
        if based && ((now >= computer.attack_ms && attacking) || pending) {
            if pending {
                self.launch_at_wonder(computer, world, now);
            } else {
                self.launch(computer, world, now);
            }
            computer.attacked_once = true;
            computer.attack_ms = self.next_attack_ms(world, computer.player, now, false);
        }
        // The wonder check (`CheckEnemyWonders_00472120`) while an enemy team is marked winning.
        if world.combat.wonders.flags[usize::from(computer.player)].winning {
            self.check_enemy_wonders(computer, world, now);
        }
        assert!(usize::from(computer.request_count) <= super::REQUESTS_MAX);
        assert!(
            !computer.attacked_once || computer.attack_ms != u32::MAX,
            "a later attack is timed"
        );
    }

    /// A group's size against `target` (`FUN_00495569`, disassembled;
    /// `notes/computer_players.md` 5.2): the target's strength times one draw between a
    /// range's low and high percentages, truncated: attribute 13 (`+0xce8`, `+0xce4`) for an
    /// attack, attribute 87 (`+0xd54`, `+0xd50`) for a defense or raid; 1 when that is 0,
    /// otherwise, for an attack, times attribute 11 by difficulty, truncated, and early in a
    /// deathmatch times attribute 105 (`computer::reuse`, as is the room it is then held to).
    /// The draw is made even when the range is one value, as the original makes it.
    pub(super) fn group_size(
        &self,
        world: &mut World<'_>,
        (player, target): (u8, u8),
        attack: bool,
        now: u32,
    ) -> u32 {
        // The selector refreshes the target's file and its own first, unforced (`FUN_00495c89`),
        // so the strength is up to 30 s old.
        self.refresh_selector_files(world, (player, target), now);
        let strength = super::intelligence::file(world, player, target).strength;
        let range = self.attributes[if attack { 13 } else { 87 }];
        let (low, high) = (range.first as f32 * 0.01, range.second as f32 * 0.01);
        // The draw stays on the stack, is multiplied by the strength and truncated (`_ftol`)
        // unrounded (00495720 to 00495739).
        let u = world.random_range_unrounded(low, high);
        #[allow(clippy::cast_sign_loss, reason = "held at 0 and above")]
        let first = (u * strength).truncate().max(0) as u32;
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "a unit count")]
        let size = if first == 0 {
            1
        } else if !attack {
            first
        } else {
            // `FUN_0043103f` returns the attribute times 0.01 on the stack; `fimul` by the
            // count and `_ftol` truncate it unrounded (00495751 to 0049575c).
            let share = self.attack_size_share();
            (share * X87::load_double(f64::from(first))).truncate().max(0) as u32
        };
        assert!(strength >= 0.0, "a strength");
        assert!(first > 0 || size == 1, "an empty group is one");
        assert!((u >= low && u <= high.max(low)) || high < low, "a draw within the range");
        if attack { self.early_deathmatch(size, now) } else { size }
    }

    /// Attribute 11 by difficulty as `FUN_0043103f` returns it: the integer slot (`+0xd30`,
    /// `+0xd34`, `+0xd38`) loaded with `fild` and times 0.01f, unrounded. The setup fills the
    /// hard slot with `_ftol` of the table's float third (part-006.c, `Initialize` 00431697),
    /// so a fraction there is truncated away.
    fn attack_size_share(&self) -> X87 {
        let a = self.attributes[11];
        let slot = match self.difficulty {
            super::Difficulty::Easy => a.first,
            super::Difficulty::Medium | super::Difficulty::Other => a.second,
            super::Difficulty::Hard => X87::load(a.third).truncate(),
        };
        let share = X87::load_double(f64::from(slot)) * 0.01f32;
        assert!(share.double().is_finite(), "a finite share");
        assert!(slot != 0 || share.double() == 0.0, "nothing from nothing");
        share
    }

    /// Attribute 12's weights, military then citizens (`+0xc64`, `+0xc60`).
    pub(super) fn weights(&self) -> (f32, f32) {
        let a = self.attributes[12];
        let weights = (a.first as f32 * 0.01, a.second as f32 * 0.01);
        assert!(weights.0.is_finite(), "a military weight");
        assert!(weights.1.is_finite(), "a citizen weight");
        weights
    }

    /// The selector's refresh (`FUN_00495c89`): the target's file, then its own, unforced and
    /// without clustering.
    pub(super) fn refresh_selector_files(
        &self,
        world: &mut World<'_>,
        (player, target): (u8, u8),
        now: u32,
    ) {
        assert!(player != 0, "a player observes");
        let weights = self.weights();
        super::intelligence::refresh(world, weights, (player, target), now, (false, false));
        super::intelligence::refresh(world, weights, (player, player), now, (false, false));
        assert!(super::intelligence::file(world, player, player).next_ms >= now, "held");
        assert!(super::intelligence::file(world, player, target).next_ms >= now, "held");
    }

    /// The launcher's draw bounds (`+0xcd8`, `+0xcdc`): attribute 25's first value, and that
    /// plus attribute 26's first, wrapping as the original's `add` does.
    fn attack_choice_bounds(&self) -> (i32, i32) {
        let a = self.attributes[25].first;
        let b = a.wrapping_add(self.attributes[26].first);
        assert!(b.wrapping_sub(a) == self.attributes[26].first, "the sum");
        assert!(self.attributes.len() > 26, "the attributes read");
        (a, b)
    }

    /// The enemies an attack may go for (`LaunchAttacks` 0046f4ff): the players other than us,
    /// not out (`+0x467`), toward whom our stance is hostile (`+0x9e4`), split into humans
    /// (slot 29) and computers. With both, one draw against attribute 91's third times 0.01
    /// ("Computer vs Computer Aggression", `+0xbb8`): below it the computers, else the humans; with
    /// one kind only, that kind, and no draw. A bit per slot.
    fn enemies(&self, world: &mut World<'_>, player: u8) -> u32 {
        let (mut humans, mut computers) = (0u32, 0u32);
        for other in 1..world.players_in_use() {
            // Out (`+0x467`): defeated, resigned or decided.
            let live = world.player(other).is_some() && !world.out(other);
            if other == player || !live || !world.at_war(player, other) {
                continue;
            }
            if world.is_human(other) {
                humans |= 1 << other;
            } else {
                computers |= 1 << other;
            }
        }
        let chance = (X87::load(self.attributes[91].third) * 0.01f32).store();
        let chosen = if humans != 0 && computers != 0 {
            if world.random_quotient() < chance { computers } else { humans }
        } else {
            humans | computers
        };
        assert!(chosen & 1 == 0, "never the world");
        assert!(chosen >> player & 1 == 0, "never ourselves");
        chosen
    }

    /// Sends an attack group against the chosen player (`computer::attack_choice`): a task
    /// naming that player and no place, handed to `CreateAttackGroup` (`computer::attack_group`),
    /// whose sub-groups each take one of the player's regions; true when a group was made.
    /// First the files on the chosen enemies are refreshed, forced and without clustering, and with
    /// any, our own unforced; then the enemy, claim and revenge candidates are found and one draw
    /// chooses among them (by default the enemy always wins, `notes/computer_players.md` 5.1).
    pub(super) fn launch(&self, computer: &mut Computer, world: &mut World<'_>, now: u32) -> bool {
        let player = computer.player;
        assert!(player != 0, "the world does not attack");
        let weights = self.weights();
        let chosen = self.enemies(world, player);
        for other in (1..world.players_in_use()).filter(|o| chosen >> o & 1 == 1) {
            super::intelligence::refresh(world, weights, (player, other), now, (true, false));
        }
        if chosen == 0 {
            return false;
        }
        // Our own file, unforced (`FUN_0047d90b`), whose site counts the claim reads.
        super::intelligence::refresh(world, weights, (player, player), now, (false, false));
        let enemy = super::attack_choice::enemy_candidate(world, player, chosen);
        super::demand::settle(computer, world);
        let demand = self.demand(computer, world);
        let claim = super::attack_choice::claim_candidate(world, player, chosen, &demand);
        let revenge = super::attack_choice::revenge_candidate(world, player, chosen);
        let fraction = world.random_quotient().double();
        let bounds = self.attack_choice_bounds();
        let candidates = (enemy, claim, revenge);
        // The task names the chosen player alone (`+0x20`): kind 0, inactive, its location
        // empty as the constructors leave it (00441fb3, 0047c4e8), which `FUN_00455251` keeps
        // empty (004552c4..004552e2) and `FUN_00454c70` does not make a kind 2 of
        // (00454cda..00454ced), so each sub-group finds its own region on entering state 0. With
        // no candidate at all the original would name nobody (`local_9c`, 0); the enemy
        // candidate exists whenever an enemy does, so the port makes no group then.
        let Some(enemy) = super::attack_choice::choose(candidates, fraction, bounds) else {
            return false;
        };
        let task = super::attack_group::Task::inactive(enemy, (0, 0), 0);
        // `CreateAttackGroup_00450f36(task, 0)`.
        let sent = self.create_attack_group(computer, world, task, 0).is_some();
        assert!(enemy != player, "the target is an enemy");
        assert!(chosen >> enemy & 1 == 1, "one of the chosen enemies");
        sent
    }

    /// The launcher's wonder branch (`LaunchAttacks` 0046f4ff with `+0x60` set): after the same
    /// choice of enemies and refresh of their files, no candidate draw; the enemy whose file
    /// has the greatest wonder share (`+0x80`, the share of its team's wonder countdown left;
    /// the first of the greatest, and only above 0) gives its team, whose wonder nearest the base
    /// ([`nearest_team_wonder`]) is the task's target (kind 7, mode 3, active;
    /// [`wonder_task`]), and a group is made of it as the launcher makes one. The pending mark is
    /// cleared when there were enemies. True when anyone went.
    fn launch_at_wonder(&self, computer: &mut Computer, world: &mut World<'_>, now: u32) -> bool {
        let player = computer.player;
        let weights = self.weights();
        let chosen = self.enemies(world, player);
        for other in (1..world.players_in_use()).filter(|o| chosen >> o & 1 == 1) {
            super::intelligence::refresh(world, weights, (player, other), now, (true, false));
        }
        if chosen == 0 {
            return false;
        }
        super::intelligence::refresh(world, weights, (player, player), now, (false, false));
        world.combat.wonders.flags[usize::from(player)].pending = false;
        // The task is handed to every sub-group as it is made (slots 60 and 5).
        let Some(task) = wonder_task(world, computer.base, player, chosen) else { return false };
        let sent = self.create_attack_group(computer, world, task, 0).is_some();
        assert!(task.active, "an active task");
        assert!(chosen >> task.enemy & 1 == 1, "one of the chosen enemies");
        sent
    }
}

/// The wonder branch's task (`LaunchAttacks` 0046f4ff, disassembled at 0046f7ad..0046f94d): of
/// `player`'s files on the `chosen` enemies (a bit per slot) the first with the greatest wonder
/// share, when above 0, names the task's player (`+0x44` into the task's `+0x20`, 0046f816), and
/// its team's wonder nearest `base` is the target. The player stays the file's whoever owns the
/// wonder: allies share one countdown, so it is the first of them, and the group is sized by
/// that player's strength.
fn wonder_task(
    world: &World<'_>,
    base: (u32, u32),
    player: u8,
    chosen: u32,
) -> Option<super::attack_group::Task> {
    assert!(chosen >> player & 1 == 0, "never ourselves");
    let mut most: Option<(u8, i32)> = None;
    for other in (1..world.players_in_use()).filter(|o| chosen >> o & 1 == 1) {
        let held = super::intelligence::file(world, player, other).wonder_share;
        if most.is_none_or(|(_, m)| m < held) {
            most = Some((other, held));
        }
    }
    let (enemy, _) = most.filter(|(_, held)| *held > 0)?;
    let wonder = nearest_team_wonder(world, base, enemy)?;
    // Its kept tile (`+0x1c`, `+0x20`; 0046f8fe): the footprint's low corner.
    let tile = world.unit(wonder).map_or((0, 0), |u| world.anchor(u));
    let point = (u16::try_from(tile.0).unwrap_or(0), u16::try_from(tile.1).unwrap_or(0));
    let kind = (super::groups::KIND_TARGET, 3);
    let theirs = |w: &crate::units::Unit| w.owner != player || w.rebuilt;
    assert!(world.unit(wonder).is_none_or(theirs), "an enemy's wonder");
    Some(super::attack_group::Task::active(enemy, kind, point, Some(wonder)))
}

#[cfg(test)]
mod tests {
    extern crate std;
    use crate::world::tests::Fixture;

    /// The wonder branch's target (0046f84a..0046f8d7): of the enemy team's wonders, the one
    /// nearest the base's integer tile, walked by player and then by each player's list from
    /// the head, the first of the nearest kept. Two wonders equally far from (30, 30) (their
    /// positions (32.5, 30.5) and (27.5, 30.5)) give the first listed, where measuring from the
    /// tile's centre (30.5, 30.5) would always pick the eastern
    /// one; a wonder of a player on another team never counts.
    #[test]
    fn the_wonder_attacked_is_the_team_s_nearest_the_base_tile() {
        let mut fixture = Fixture::sized(32);
        fixture.players = 4;
        fixture.sets = std::vec![[0u64; crate::effects::SET_WORDS]; 133];
        fixture.sets[132][0] = 1 << 4;
        let mut world = fixture.world(3);
        let east = world.spawn(2, 4, 32.5, 30.5, None).unwrap();
        let west = world.spawn(2, 4, 27.5, 30.5, None).unwrap();
        let stranger = world.spawn(3, 4, 40.5, 40.5, None).unwrap();
        world.load_teams(&mut |push| {
            for player in 1..4 {
                let mut team = crate::teams::Team::EMPTY;
                team.add(player);
                push(team);
            }
        });
        assert_ne!(world.team_index(3), world.team_index(2), "another team");
        let first = world
            .owner_list(2)
            .map(|at| world.units()[crate::map::index(at)].id)
            .find(|id| [east, west].contains(id))
            .unwrap();
        assert_eq!(super::nearest_team_wonder(&world, (30, 30), 2), Some(first), "listed first");
        assert_eq!(super::nearest_team_wonder(&world, (28, 30), 2), Some(west));
        assert_eq!(super::nearest_team_wonder(&world, (30, 30), 3), Some(stranger), "its own");
        // Destroyed, it is still on its player's list, and so still the nearest.
        world.remove(world.index_of(west).unwrap());
        assert!(world.unit(west).is_some_and(|u| !u.alive), "a ruin");
        assert_eq!(super::nearest_team_wonder(&world, (28, 30), 2), Some(west), "still listed");
    }

    /// The wonder branch's task names the file's player and not the wonder's owner (0046f813):
    /// players 1 and 2 are allies whose files show the same share left, and player 2 owns the
    /// only wonder, so player 3's attack goes at that wonder against player 1, the first of the
    /// two; against player 2 once its file shows more; and nowhere with no countdown (mixed
    /// deathmatch 1107, tick 10,053).
    #[test]
    fn a_wonder_attack_names_the_first_ally_of_its_owner() {
        let mut fixture = Fixture::sized(32);
        fixture.players = 4;
        fixture.sets = std::vec![[0u64; crate::effects::SET_WORDS]; 133];
        fixture.sets[132][0] = 1 << 4;
        let mut world = fixture.world(3);
        let wonder = world.spawn(2, 4, 32.5, 30.5, None).unwrap();
        world.load_teams(&mut |push| {
            for players in [&[1u8, 2][..], &[3]] {
                let mut team = crate::teams::Team::EMPTY;
                for player in players {
                    team.add(*player);
                }
                push(team);
            }
        });
        let chosen = 1 << 1 | 1 << 2;
        assert!(super::wonder_task(&world, (30, 30), 3, chosen).is_none(), "no countdown");
        world.intelligence[3][1].wonder_share = 40;
        world.intelligence[3][2].wonder_share = 40;
        let task = super::wonder_task(&world, (30, 30), 3, chosen).unwrap();
        assert_eq!((task.enemy, task.target), (1, Some(wonder)), "the first file's player");
        world.intelligence[3][2].wonder_share = 41;
        let task = super::wonder_task(&world, (30, 30), 3, chosen).unwrap();
        assert_eq!((task.enemy, task.target), (2, Some(wonder)), "the greatest share");
    }

    /// Attribute 11's hard slot is the table's float third truncated by the setup
    /// (`FUN_0043103f` reads the integer `+0xd38`): 150.7 sizes as 150, while easy and medium
    /// take their integers.
    #[test]
    fn the_hard_size_share_is_truncated() {
        use crate::computer::{ATTRIBUTE_COUNT, Attribute, Computers, Difficulty, Roster};
        use crate::scalar::X87;
        let mut fixture = Fixture::new();
        let world = fixture.world(1);
        let mut attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        attributes[11] = Attribute { first: 80, second: 110, third: 150.7 };
        let roster = Roster { citizen: 2, town_center: 4, ..Roster::default() };
        let share = |difficulty| {
            let computers = Computers::new(&world, 1 << 1, &attributes, roster, difficulty);
            computers.attack_size_share().double()
        };
        let expected = |slot: i32| (X87::load_double(f64::from(slot)) * 0.01f32).double();
        assert_eq!(share(Difficulty::Hard), expected(150), "truncated");
        assert_ne!(share(Difficulty::Hard), (X87::load(150.7) * 0.01f32).double());
        assert_eq!(share(Difficulty::Easy), expected(80));
        assert_eq!(share(Difficulty::Medium), expected(110));
    }

    /// The land favorite is drawn from the land classes of exactly the epoch, and never a
    /// limited unit: the fixture's class 2 (tech 9000, epoch 0, a price) made a land unit.
    #[test]
    fn the_land_favorite_is_of_the_epoch() {
        let mut fixture = Fixture::new();
        fixture.classes[2].unit_class = super::LAND;
        (fixture.classes[2].unit_kind, fixture.classes[2].attack) = (2, 1.0);
        let mut world = fixture.world(5);
        assert_eq!(
            super::draw_favorite(&mut world, 1, 0, super::super::intelligence::LAND),
            Some(2),
            "the only land class"
        );
        assert_eq!(
            super::draw_favorite(&mut world, 1, 1, super::super::intelligence::LAND),
            None,
            "none of another epoch"
        );
        let mut limited = Fixture::new();
        (limited.classes[2].unit_class, limited.classes[2].attack) = (super::LAND, 1.0);
        limited.classes[2].unit_kind = super::LIMITED_KIND;
        let mut world = limited.world(5);
        assert_eq!(
            super::draw_favorite(&mut world, 1, 0, super::super::intelligence::LAND),
            None,
            "never a limited unit"
        );
    }

    /// The combat manager's think (004720d8) with its personnel due and no attack: the update
    /// (0048294d) lets go and lapses what it holds and asks for nobody, however rich and
    /// unarmed the player is and though an enemy stands by: soldiers are asked for only by the
    /// attack and defence groups' own requests. Nothing is drawn and nothing is spent.
    #[test]
    fn the_personnel_asks_for_no_soldiers() {
        use crate::computer::{ATTRIBUTE_COUNT, Attribute, Computers, Difficulty, Roster};
        let mut fixture = Fixture::sized(16);
        fixture.players = 3;
        (fixture.classes[1].tech_id, fixture.classes[1].unit_kind) = (9000, 1);
        let mut world = fixture.world(7);
        world.set_war(1, 2, true);
        world.set_war(2, 1, true);
        for (player, x) in [(1, 10.5), (2, 22.5)] {
            world.spawn(player, 4, x, 16.5, None).unwrap();
            world.spawn(player, 2, x, 20.5, None).unwrap();
        }
        world.set_stockpile(1, [0, 0, 9000, 9000, 9000, 9000, 9000]);
        let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        let soldiers = [Some(1), None, None, None];
        let roster = Roster { citizen: 2, town_center: 4, soldiers, ..Roster::default() };
        let computers = Computers::new(&world, 1 << 1, &attributes, roster, Difficulty::Medium);
        computers.start(&mut world); // the unit manager's records
        let mut computer = computers.computer(&world, 1);
        computer.favorite = Some(1);
        (computer.favorite_epoch, computer.attack_ms) = (0, u32::MAX);
        assert!(super::trainable(&world, 1, 1), "a soldier to be had");
        assert!(computer.personnel_ms <= 30_000, "the update due");
        let drawn = world.random_state();
        computers.military(&mut computer, &mut world, 30_000);
        assert_eq!(computer.personnel_ms, 60_000, "it ran");
        assert_eq!(computer.request_count, 0, "nobody asked for");
        assert_eq!(world.random_state(), drawn, "nothing drawn");
        assert_eq!(world.player(1).unwrap().stockpile[2..], [9000; 5], "nothing spent");
    }

    /// The favorite screen (0042d4a1) asks only that the class's tech be neither obsolete nor
    /// disabled, never that it can be had now: class 2, whose tech waits for a prerequisite
    /// never researched, is still drawn; once its tech is disabled it is not.
    #[test]
    fn a_favorite_need_not_be_available_yet() {
        let mut fixture = Fixture::new();
        fixture.classes[2].unit_class = super::LAND;
        (fixture.classes[2].unit_kind, fixture.classes[2].attack) = (2, 1.0);
        let at = fixture.techs.iter().position(|t| t.id == 9000).unwrap();
        fixture.techs[at].prerequisites[0] = 9999;
        let mut world = fixture.world(5);
        let tech = *crate::techs::find(world.rules.techs, 9000).unwrap();
        assert!(!world.available(1, &tech), "its prerequisite is not met");
        let land = super::super::intelligence::LAND;
        assert_eq!(super::draw_favorite(&mut world, 1, 0, land), Some(2), "drawn all the same");
        world.apply_obsolete_techs(1, [9000].into_iter());
        assert_eq!(super::draw_favorite(&mut world, 1, 0, land), None, "not once obsolete");
    }

    /// A file whose disabled list leaves an editor-only tech out opens it, so its class is a
    /// favorite like any other, at no price too. Liveprep-two's computer player draws two each
    /// for the heroes 512, 268 and 390 of epochs 7, 8 and 9 as it loads, the classes read from
    /// NeoEE's own lists at those draws (`cargo oracle replay --draws`, 2026-12-22).
    #[test]
    fn an_opened_editor_only_class_is_a_favorite() {
        let mut fixture = Fixture::new();
        fixture.classes[2].unit_class = super::LAND;
        (fixture.classes[2].unit_kind, fixture.classes[2].attack) = (2, 1.0);
        let at = fixture.techs.iter().position(|t| t.id == 9000).unwrap();
        (fixture.techs[at].editor_only, fixture.techs[at].costs) = (true, Default::default());
        let mut world = fixture.world(5);
        let land = super::super::intelligence::LAND;
        assert_eq!(super::draw_favorite(&mut world, 1, 0, land), None, "closed as made");
        world.apply_disabled_techs(1, core::iter::empty());
        assert_eq!(super::draw_favorite(&mut world, 1, 0, land), Some(2), "opened by the file");
        let mut kindless = Fixture::new();
        kindless.classes[2].unit_class = super::LAND;
        (kindless.classes[2].unit_kind, kindless.classes[2].attack) = (0, 1.0);
        let mut world = kindless.world(5);
        assert_eq!(super::draw_favorite(&mut world, 1, 0, land), None, "no list for kind 0");
    }
}
