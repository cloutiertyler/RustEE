//! Research: a building researches a tech, and its event's effects change the player's class
//! stats or convert its units (`notes/economy.md` 5).
//!
//! Effects run in the event's order. A stat change applies exactly one of its amounts: `add`
//! if set, else `multiply` as a fraction of the class's original value (so multipliers stack
//! additively), else `set`, else zero. Integer stats truncate, with the original's 0.0001 nudge
//! except on gather times. Max hit points rescale living units, rounding up; sight changes
//! restamp living units. Kind 10 researches another tech for free, through a bounded worklist
//! rather than recursion. Kind 9 makes a tech obsolete. Kind 8 sets a prerequisite bit on the
//! named tech for the researched one (`crate::tech_nodes`, which statistic 22 counts); in the
//! shipped data every such pair is one of the named tech's four prerequisites and every
//! prerequisite has its kind 8, so `available`, which tests the prerequisites directly, gives
//! the same answer. Graphics, sounds and buttons (kinds 1, 6,
//! 15 to 18, 20 and 21) replace the class's media for the player (`crate::media`); kind 11
//! plays a sound (`crate::tech_sound`).

use crate::classes::{Class, GATHER_SLOTS};
use crate::effects::Effect;
use crate::scalar::X87;
use crate::units::{Item, Order, QUEUE_MAX};
use crate::world::World;

/// Techs freed by one research, at most (kind 10 chains are short: two in the data).
const FREE_RESEARCH_MAX: usize = 8;
const EFFECT_ATTRIBUTE: i32 = 2;
const EFFECT_RESEARCH: i32 = 10;
/// The attribute that raises the player's population cap rather than a class's stat.
const POPULATION_CAP: i32 = 23;
/// The attribute that sets the player's tribute tax (005ba6d6).
const TRIBUTE_ATTRIBUTE: i32 = 38;
/// The tribute tax a player starts with (`DAT_0082d12c`, written to `player+0xa38`).
const TRIBUTE_TAX: f32 = 0.4;
pub(crate) const EFFECT_CONVERT: i32 = 19;
/// Effect kind 9: the named tech becomes obsolete for the player (`FUN_005baf21`).
const EFFECT_OBSOLETE: i32 = 9;
/// Effect kind 8: the named tech's prerequisite bit for the researched one (`crate::tech_nodes`).
const EFFECT_PREREQUISITE: i32 = 8;

impl<'a> World<'a> {
    /// Whether `player` has researched the tech at position `tech` of the rules' techs.
    pub fn researched(&self, player: u8, tech: u16) -> bool {
        let words = &self.player_state(player).researched;
        let word = words.get(usize::from(tech) / 64).copied().unwrap_or(0);
        assert!(usize::from(tech) / 64 < words.len() || word == 0);
        assert!(usize::from(tech) < crate::techs::TECH_COUNT_MAX, "positions in the techs");
        word >> (tech % 64) & 1 == 1
    }

    /// A command from `player` for its building `building` to research tech `tech_id`; ignored
    /// unless it is a research tech (it makes no unit) whose node may be queued
    /// ([`World::research_queued`]) and the player can pay, which happens now.
    pub(crate) fn order_research(&mut self, player: u8, building: u32, tech_id: i32) {
        let Some(index) = self.owned(player, building) else { return };
        self.research_at(player, index, tech_id);
    }

    /// [`World::order_research`] at the building in slot `index`, which need not live, as
    /// [`World::train_at`]: a body pays and queues as a living building does, its queue never
    /// runs, and the tech's node stays closed for good (`+0x1d`, which only a refund or a
    /// cleared queue opens: 005e94c1 runs at the kill, before). **[likely: once the body is
    /// deleted (`DeleteQueuedUnits` 0055f947 frees it), the record's pointer is the freed unit's,
    /// which 004865d3 and 005e8908 read as it was left; a block the heap gave out again would
    /// make the original do anything]**.
    pub(crate) fn research_at(&mut self, player: u8, index: u32, tech_id: i32) {
        assert!(index < self.unit_count, "a unit of the table");
        assert_eq!(self.units[crate::map::index(index)].owner, player, "its own building");
        let Ok(position) = self.rules.techs.binary_search_by_key(&tech_id, |t| t.id) else {
            return;
        };
        let tech = self.rules.techs[position];
        let position = u16::try_from(position).expect("under TECH_COUNT_MAX");
        let producer = self.units[crate::map::index(index)];
        // `StartTrainingOrResearch_005e8908` asks neither whether the tech is available nor
        // whether the building makes it (as `World::order_train`), nor whether it is researched:
        // only its node's `+0x1d`. One researched without a queue (with a starting epoch, freed
        // by another tech, a trigger's) never had that cleared, so it is taken and paid for, and
        // dropped at its turn (`World::drop_unavailable`). NeoEE's panel offers none, but the
        // port's did until ab24364f3, and refusing it left a player 25 wood and gold richer than
        // NeoEE had them (party game of 2026-12-23, tick 53,660; the games parted at 58,813).
        if tech.object >= 0 {
            return;
        }
        // A tech that makes nothing clears its node's "may be queued" flag once queued, and a
        // refund sets it again (`FUN_005e8908`, `notes/economy.md` 4.1): one queue at a time.
        if self.research_queued(player, position) {
            return;
        }
        // At the building's object (`StartTrainingOrResearch_005e8908`, slots 32 and 45).
        let price = self.research_price_at(player, &tech, Some(producer.class));
        if !self.pay_tech(player, &tech, &price) {
            return;
        }
        let building = self.units[crate::map::index(index)];
        let length = usize::from(building.queue_length);
        // An epoch goes in front of the waiting items, behind the one in production.
        let at = if tech.is_epoch() {
            usize::from(building.production_milliseconds != 0)
        } else {
            length
        };
        let at = at.min(length);
        self.queue_insert(index, at, Item::Research(position));
        assert!(usize::from(self.units[crate::map::index(index)].queue_length) <= QUEUE_MAX);
        self.research_shut(player, position);
    }

    /// Whether tech `position`'s node may not be queued (`+0x1d` clear): it waits in, or is in
    /// production at, any of `player`'s buildings, a body's included (`World::train_at`), or it
    /// left a queue with no refund, done or dropped, or a load shut it ([`World::tech_shut`]);
    /// unless a refund or a cleared queue opened it since ([`World::research_open_again`]).
    /// Whether it is researched says nothing: one given free was never shut.
    pub fn research_queued(&self, player: u8, position: u16) -> bool {
        // A body's queue was emptied as it died, so it holds a tech only when a computer player
        // started one there since (`World::research_at`), which leaves the node closed.
        let queued = self.units[..crate::map::index(self.unit_count)].iter().any(|unit| {
            unit.owner == player
                && unit.queue_length > 0
                && self.queue(unit).contains(&Item::Research(position))
        });
        assert!(usize::from(position) < self.rules.techs.len(), "a tech of the rules");
        assert!(usize::from(player) < crate::world::PLAYER_COUNT_MAX, "a player slot");
        (queued || self.tech_shut(player, position)) && !self.research_open_again(player, position)
    }

    /// Tech `tech` came out of `owner`'s production (`EETechTree::ResearchTech` 005bc4b6): it is
    /// researched, or, done already (queued twice, [`World::research_reopened`]), its event does
    /// not run again (`Research` 005bde0f answers 2), but a counting tech counts toward the next
    /// epoch once more, and an epoch in statistic 12. A tech disabled while it was made is not
    /// researched (`MarkResearched` 005bf335 answers 9). Its other refusal, a node not available
    /// (`+6`), cannot happen here: production starts on an available node, and nothing clears it.
    pub(crate) fn finish_research(&mut self, owner: u8, tech: u16) {
        assert!(usize::from(tech) < self.rules.techs.len(), "a tech of the rules");
        // Only a refund or a cleared queue sets its node's `+0x1d` again (005ef6a7, 005ef738,
        // 005e94c1, 005eec61), so one done in a queue is never queued twice until a load.
        self.research_stays_shut(owner, tech);
        let epoch = self.rules.techs[usize::from(tech)].is_epoch();
        if !epoch && !self.slot_six_takes(owner, tech) {
            return;
        }
        if !self.researched(owner, tech) {
            self.complete_research(owner, tech);
        } else if epoch {
            self.raise_statistic(owner, crate::statistics::EPOCH, 1);
        } else {
            self.count_researched_again(owner, tech);
        }
        assert!(self.researched(owner, tech), "researched, now or before");
    }

    /// Whether tech `tech_id` is disabled for `player` (the node's `+0x1e`): by its scenario,
    /// by a tech it needs being disabled, or, once the stored tree is applied, as editor-only.
    pub fn tech_disabled(&self, player: u8, tech_id: i32) -> bool {
        let Ok(at) = self.rules.techs.binary_search_by_key(&tech_id, |t| t.id) else {
            return false;
        };
        assert!(at / 64 < crate::world::RESEARCHED_WORDS, "a position in the techs");
        assert!(usize::from(player) < crate::world::PLAYER_COUNT_MAX, "a player slot");
        self.disabled_at(player, at)
    }

    /// Applies a scenario player's tech tree's disabled list (`ApplyStoredDisabled` 005bb959,
    /// `notes/economy.md` 4.6): each listed tech is disabled, and with it every tech that needs
    /// it (`SetDisabled` 005bf3b3); then every editor-only tech not listed is enabled, and with
    /// it every tech it needs. Editor-only techs are closed by their disabled bits from here on.
    pub fn apply_disabled_techs(&mut self, player: u8, disabled: impl Iterator<Item = i32>) {
        assert!(usize::from(player) < crate::world::PLAYER_COUNT_MAX, "a player slot");
        self.build_editor_bits(player);
        let mut listed = [0u64; crate::world::RESEARCHED_WORDS];
        for id in disabled.take(crate::techs::TECH_COUNT_MAX) {
            if let Ok(at) = self.rules.techs.binary_search_by_key(&id, |t| t.id) {
                listed[at / 64] |= 1 << (at % 64);
                self.set_tech_disabled(player, id, true, true);
            }
        }
        let count = self.rules.techs.len();
        for at in (0..count).rev() {
            let tech = self.rules.techs[at];
            if tech.editor_only && listed[at / 64] >> (at % 64) & 1 == 0 {
                self.set_tech_disabled(player, tech.id, false, true);
            }
        }
        assert!(self.editor_techs[usize::from(player)], "editor-only techs held as bits");
        assert!(count <= crate::techs::TECH_COUNT_MAX, "a bounded tree");
    }

    /// Applies a scenario player's tech tree's obsolete list (`FUN_005bf4c8(1, 1)` at game
    /// start, after the disabled list; `notes/economy.md` 4.6): each listed tech becomes
    /// unavailable, alone (unlike a disabled one, what needs it is untouched). No shipped tech
    /// has an obsolete event to run (`notes/economy.md` 4.5).
    pub fn apply_obsolete_techs(&mut self, player: u8, obsolete: impl Iterator<Item = i32>) {
        assert!(usize::from(player) < crate::world::PLAYER_COUNT_MAX, "a player slot");
        let mut marked = 0usize;
        for id in obsolete.take(crate::techs::TECH_COUNT_MAX) {
            if let Ok(at) = self.rules.techs.binary_search_by_key(&id, |t| t.id) {
                self.obsolete[usize::from(player)][at / 64] |= 1 << (at % 64);
                marked += 1;
            }
        }
        assert!(marked <= self.rules.techs.len(), "a tech once at most each");
        assert!(!self.tech_obsolete(player, i32::MIN), "an unknown id is never marked");
    }

    /// Effect kind 9 (`FUN_005baf21` → `EETechTreeEpoch::MakeObsolete_005bdbac` →
    /// `EETechTreeNode::SetObsolete`): the tech `tech_id` becomes obsolete for `player`, alone,
    /// as a stored obsolete list makes it. An epoch is obsoleted only while the player has not
    /// reached it. The shipped upgrade lines use it to retire the unit they replace (tech 3080
    /// retires the Clubman's 1073); no shipped tech has an obsolete event to run.
    pub(crate) fn obsolete_tech(&mut self, player: u8, tech_id: i32) {
        let Ok(at) = self.rules.techs.binary_search_by_key(&tech_id, |t| t.id) else { return };
        let tech = self.rules.techs[at];
        if tech.is_epoch() && i32::from(self.player_state(player).epoch) >= tech.id {
            return;
        }
        self.obsolete[usize::from(player)][at / 64] |= 1 << (at % 64);
        assert!(self.tech_obsolete(player, tech_id), "obsolete now");
        assert!(!self.available(player, &tech), "an obsolete tech is not offered");
    }

    /// Whether `player` may research or build `tech` now (`EETechTreeNode::virtual_1`,
    /// `notes/economy.md` 4.5): its epoch is reached and it is not obsolete, it is not an
    /// editor-only tech, every prerequisite is met (an epoch reached, or a tech researched),
    /// and an epoch is the next one with enough counting techs completed.
    pub fn available(&self, player: u8, tech: &crate::techs::Tech) -> bool {
        let state = self.player_state(player);
        let current = state.epoch;
        let editor_closed = tech.editor_only && !self.editor_techs[usize::from(player)];
        // A node a trigger reset (`crate::tech_triggers`) spans epochs 0 to 14 and has every
        // prerequisite bit set.
        let opened = self
            .rules
            .techs
            .binary_search_by_key(&tech.id, |t| t.id)
            .is_ok_and(|at| self.tech_opened(player, at));
        let early = tech.epoch > current && !tech.is_epoch() && !opened;
        if editor_closed || early || tech.expired_at(current) && !opened {
            return false;
        }
        if self.tech_disabled(player, tech.id) || self.tech_obsolete(player, tech.id) {
            return false;
        }
        let met = opened
            || tech.prerequisites.iter().all(|id| {
                if (0..i32::from(crate::techs::EPOCH_COUNT)).contains(id) {
                    u8::try_from(*id).is_ok_and(|epoch| epoch <= current)
                } else {
                    self.rules.techs.binary_search_by_key(id, |t| t.id).is_ok_and(|at| {
                        self.researched(player, u16::try_from(at).expect("under TECH_COUNT_MAX"))
                    })
                }
            });
        // An epoch past the highest allowed never opens (`RefreshAvailability` 005bdcfe,
        // `CountTowardAdvance` 005bd9b8).
        let epoch_open = !tech.is_epoch() || {
            let next = u8::try_from(tech.id).expect("an epoch id");
            let progress = state.epoch_progress[usize::from(next)];
            let counted = next == current + 1 && progress >= tech.advance_required;
            (counted || opened && next > current) && next <= self.highest_epoch(player)
        };
        assert!(current < crate::techs::EPOCH_COUNT);
        assert!(!tech.is_epoch() || tech.object < 0, "epochs make nothing");
        assert!(tech.end_epoch >= current || opened, "obsolete techs returned above");
        met && epoch_open && self.wonder_open(player, tech)
    }

    /// Gives `player` the tech `tech_id` at once, free, as a scenario's starting techs are
    /// given; false if there is no such tech or it is already researched.
    pub fn grant(&mut self, player: u8, tech_id: i32) -> bool {
        assert!(self.player(player).is_some(), "only players in the game research");
        let Ok(position) = self.rules.techs.binary_search_by_key(&tech_id, |t| t.id) else {
            return false;
        };
        let position = u16::try_from(position).expect("under TECH_COUNT_MAX");
        if self.researched(player, position) {
            return false;
        }
        self.complete_research(player, position);
        assert!(self.researched(player, position));
        true
    }

    /// Marks the tech researched for `owner` and runs its event, then any techs it frees; a
    /// counting tech counts toward the next epoch (`EETechTree::ResearchTech`, slot 4).
    pub(crate) fn complete_research(&mut self, owner: u8, tech: u16) {
        assert!(usize::from(tech) < self.rules.techs.len(), "a tech of the rules");
        self.complete_research_counted(owner, tech, true);
        assert!(self.researched(owner, tech), "researched now");
    }

    /// As [`World::complete_research`], but the tech itself counts toward the next epoch only
    /// with `counts`: node slot 6 (`MarkResearched` 005bf335) does not count, slot 4 does.
    /// Techs its event frees carry their own: a free research (kind 10, `TechEffectResearchTech`
    /// 005baedd) is node slot 6 and does not count; a converted unit's class tech is slot 4
    /// (`EEPlayer::AddUnit` 005549d1) and does.
    pub(crate) fn complete_research_counted(&mut self, owner: u8, tech: u16, counts: bool) {
        let mut pending = [(0u16, false); FREE_RESEARCH_MAX];
        pending[0] = (tech, counts);
        let (mut next, mut length) = (0usize, 1usize);
        while next < length {
            let (tech, counts) = pending[next];
            next += 1;
            if self.researched(owner, tech) {
                continue;
            }
            let words = &mut self.player_state_mut(owner).researched;
            words[usize::from(tech) / 64] |= 1 << (tech % 64);
            self.advance_epochs(owner, tech, counts);
            // An epoch satisfies its nodes' epoch bit before its event (`Research` 005bde0f).
            let own = self.rules.techs[usize::from(tech)];
            if own.is_epoch() {
                let epoch = u8::try_from(own.id).expect("an epoch id");
                if epoch <= self.highest_epoch(owner) {
                    self.satisfy_epoch_nodes(owner, epoch);
                }
            }
            let event = self.rules.techs[usize::from(tech)].research_event;
            let catalog = self.rules.catalog;
            for effect in catalog.event(event) {
                let freed = self.apply_effect(owner, tech, effect);
                if let Some(freed) = freed {
                    crate::room::push("techs one frees", &mut pending, &mut length, freed);
                }
            }
            // An epoch researched in play tells the computer players after its event:
            // `EETechTreeEpoch::Research` (005bde0f) runs `RunTechEvent`, then `OnResearched`
            // (005bc3b1), which calls the player's slot 41 (`OnTechResearched`,
            // `computer::new_epoch`) and then raises statistic 19.
            let researched = self.rules.techs[usize::from(tech)];
            if counts && researched.is_epoch() {
                self.epoch_researched(owner, u8::try_from(researched.id).expect("an epoch id"));
            }
            // Then the tree's `OnResearched` (005bc3b1), after the player's slot 41: one more
            // tech researched, every node and epoch alike.
            self.raise_statistic(owner, crate::statistics::TECHS_RESEARCHED, 1);
        }
        assert!(self.researched(owner, tech));
        assert!(next == length && length <= FREE_RESEARCH_MAX, "the worklist drained");
    }

    /// Epoch bookkeeping when `tech` completes (`FUN_005bd9b8`, `FUN_005bde0f`): a counting
    /// tech counts toward the epoch after the current one, and an epoch becomes the current
    /// one. A passed tech is obsolete through `available` (its end epoch reached); its obsolete
    /// event (record `0x78`, node `+0x54`) is none in every shipped tech, so there is nothing to
    /// run (`notes/economy.md` 4.5).
    /// Only an epoch within the highest allowed is counted toward (`CountTowardAdvance`
    /// 005bd9b8), and only when `counts`.
    fn advance_epochs(&mut self, owner: u8, tech: u16, counts: bool) {
        let tech = self.rules.techs[usize::from(tech)];
        let highest = usize::from(self.highest_epoch(owner));
        let state = self.player_state_mut(owner);
        let next = usize::from(state.epoch) + 1;
        let open = next < state.epoch_progress.len() && next <= highest;
        if counts && tech.counts_toward_next_epoch && open {
            state.epoch_progress[next] = state.epoch_progress[next].saturating_add(1);
        }
        if tech.is_epoch() {
            let epoch = u8::try_from(tech.id).expect("an epoch id");
            state.epoch = state.epoch.max(epoch);
        }
        assert!(state.epoch < crate::techs::EPOCH_COUNT);
        assert!(!tech.is_epoch() || state.epoch >= u8::try_from(tech.id).expect("an epoch id"));
        // An epoch researched as a tech counts one more (`EETechTree::ResearchTech` 005bc4b6,
        // statistic 12 after `Research` returns 0); the starting epochs, researched through
        // `ResearchSelf` (005bddf9) straight to `Research` (005bde0f), which records none, do not.
        if counts && tech.is_epoch() {
            self.raise_statistic(owner, crate::statistics::EPOCH, 1);
        }
    }

    /// Applies one effect of tech `tech` (a position in the techs) for `owner`; returns a tech
    /// it researches with it, and whether that one counts toward the next epoch: a free
    /// research (kind 10) or a converted unit's class tech (kind 19). Graphics, sounds and
    /// buttons go to `crate::media`.
    fn apply_effect(&mut self, owner: u8, tech: u16, effect: &Effect) -> Option<(u16, bool)> {
        assert!(self.player(owner).is_some(), "effects run for players in the game");
        if self.apply_media(owner, tech, effect) {
            return None;
        }
        match effect.kind {
            EFFECT_ATTRIBUTE if effect.attribute == POPULATION_CAP => {
                // The player's cap, once per effect (`+0xb20 += trunc(add)`, `notes/economy.md` 5.3).
                #[allow(clippy::cast_possible_truncation, reason = "a small amount")]
                let add = effect.add.clamp(-10_000.0, 10_000.0) as i32;
                assert_eq!(effect.attribute, POPULATION_CAP, "the cap's attribute");
                let bonus = &mut self.population_tech_bonus[usize::from(owner)];
                *bonus = bonus.saturating_add(add);
                assert!(self.population_cap(owner).is_none_or(|c| c < u32::MAX), "a finite cap");
                None
            }
            EFFECT_ATTRIBUTE => {
                let count = u16::try_from(self.rules.classes.len()).expect("under CLASS_COUNT_MAX");
                for class in 0..count {
                    if self.targets(effect, class) {
                        self.change_stat(owner, class, effect);
                    }
                }
                None
            }
            // The converted units are built anew (`ReplaceUnitWithClass_0062f192`), and their
            // `EEPlayer::AddUnit` (005549d1) researches the new class's tech through tree slot 4,
            // counting. The original adds them at the tick's end, with every unit made in the
            // tick (`EEPhysics_cpp_00545c8f` → `RTSPlayer::AddPendingUnits` 0055f8bb), as the
            // port does while a tick runs (`World::list_pending`); between ticks (a file's
            // techs applied at the start) it researches it after this research.
            // A file's techs convert nothing as it loads: `RunTechEffect` (005ba0d2) passes the
            // kind over while the loading flag `DAT_00918e98` is up, so a class's upgrades, its
            // production and its units are as saved.
            EFFECT_CONVERT if self.recording.loading => None,
            EFFECT_CONVERT => {
                let freed = self.convert_units(owner, effect.object, effect.target_object);
                freed.map(|position| (position, true))
            }
            EFFECT_PREREQUISITE => {
                let id = self.rules.techs[usize::from(tech)].id;
                self.satisfy_named(owner, effect.tech_id, id);
                None
            }
            EFFECT_OBSOLETE => {
                self.obsolete_tech(owner, effect.tech_id);
                None
            }
            // `TechEffectResearchTech` (005baedd) calls the node's slot 6 (`MarkResearched`
            // 005bf335): only an available node (`+6`) it takes is researched, not counting.
            // The original runs it inside this event's loop, the port after the event; the
            // data's two (House and Citizen, from 1069 and 1074) have no effects of their own.
            EFFECT_RESEARCH => {
                let found = self.rules.techs.binary_search_by_key(&effect.tech_id, |t| t.id).ok();
                assert!(found.is_none_or(|position| position < self.rules.techs.len()));
                let found = found.map(|at| u16::try_from(at).expect("under TECH_COUNT_MAX"));
                let nodes = &self.tech_nodes[usize::from(owner)];
                let taken =
                    found.filter(|at| nodes.available(*at) && self.slot_six_researches(owner, *at));
                taken.map(|position| (position, false))
            }
            crate::tech_sound::EFFECT_PLAY_SOUND => {
                self.tech_sounds.push(effect.sound);
                None
            }
            _ => None,
        }
    }

    /// Whether an effect reaches class `class`: its object if that is a class, else the
    /// members of its unit set.
    fn targets(&self, effect: &Effect, class: u16) -> bool {
        let classes = self.rules.classes;
        let single = u16::try_from(effect.object)
            .ok()
            .filter(|c| classes.get(usize::from(*c)).is_some_and(|k| k.present));
        let reaches = match single {
            Some(only) => class == only,
            None => {
                classes[usize::from(class)].present
                    && self.rules.catalog.in_set(effect.unit_set, class)
            }
        };
        assert!(!reaches || classes[usize::from(class)].present);
        assert!(usize::from(class) < classes.len(), "a class of the rules");
        reaches
    }

    /// Changes one stat of `owner`'s class `class` (`FUN_005ba67e`; attributes in
    /// `notes/economy.md` 5.3).
    pub(crate) fn change_stat(&mut self, owner: u8, class: u16, effect: &Effect) {
        let base = self.rules.classes[usize::from(class)];
        let current = *self.kind(owner, class);
        let mut changed = current;
        match effect.attribute {
            1 => changed.attack = float_change(current.attack, base.attack, effect),
            2 => {
                let reload = int_change(
                    i64::from(current.reload_milliseconds),
                    i64::from(base.reload_milliseconds),
                    effect,
                    true,
                );
                changed.reload_milliseconds = u32::try_from(reload.max(0)).unwrap_or(u32::MAX);
            }
            3 => changed.range = float_change(current.range, base.range, effect).max(0.0),
            4 => {
                changed.line_of_sight =
                    float_change(current.line_of_sight, base.line_of_sight, effect).max(0.0)
            }
            6 => {
                let hit_points = int_change(
                    i64::from(current.hit_points),
                    i64::from(self.variant_hit_points(class)),
                    effect,
                    true,
                );
                changed.hit_points = u32::try_from(hit_points.max(1)).unwrap_or(u32::MAX);
            }
            9 => {
                let speed =
                    float_change(current.maximum_velocity, base.maximum_velocity, effect).max(0.0);
                crate::classes::set_speed(&mut changed, &base, speed);
            }
            16..=21 => {
                let slot = usize::try_from(effect.attribute - 16).expect("16 to 21");
                changed.armor[slot] = float_change(current.armor[slot], base.armor[slot], effect);
            }
            26..=29 | 31..=33 => {
                let slot = usize::try_from(if effect.attribute <= 29 {
                    effect.attribute - 26
                } else {
                    effect.attribute - 27
                })
                .expect("in range");
                assert!(slot < GATHER_SLOTS);
                // With nothing to add, multiply or set, the time stays (005baff4), where the
                // other whole stats would be set to 0.
                if effect.add == 0.0 && effect.multiply == 0.0 && effect.set == 0.0 {
                    return;
                }
                let time = int_change(
                    i64::from(current.gather_milliseconds[slot]),
                    i64::from(base.gather_milliseconds[slot]),
                    effect,
                    false,
                );
                changed.gather_milliseconds[slot] = u32::try_from(time.max(0)).unwrap_or(u32::MAX);
            }
            _ => {
                if !change_power(&mut changed, &base, effect) {
                    return;
                }
            }
        }
        assert_eq!(changed.present, current.present, "effects never create or remove a class");
        self.replace_class(owner, class, current, changed);
        if effect.attribute == 10 && !self.recording.loading {
            // Case 10 of 005ba67e: a flier keeps its share of the flight time, rounded up.
            let change = (current.flight_milliseconds, changed.flight_milliseconds);
            self.rescale_units(owner, class, change, false, |unit, change| {
                unit.flight_milliseconds =
                    crate::upgrades::share_raised(unit.flight_milliseconds, change);
            });
        }
        if effect.attribute == 40 {
            self.remake_area_effects(owner, class);
        }
    }

    /// The share of a tribute `player` pays on top of it (`player+0xa38`): 0.4 at the start
    /// (`DAT_0082d12c`, 00557446), then what a tech with attribute 38 sets, the effect's
    /// `multiply` (005ba6d6). Only the diplomacy form reads it (`GetTributeLimit` 005c52e3,
    /// `EEUIEDSTributeLClick` 005c5737, `EEUIEDSTributeRClick` 005c5879, `RefundTributes`
    /// 005c53a4), so it is found from the techs researched rather than kept; the game's data has
    /// one such effect. Of several the last tech's would count, not the last researched
    /// **[port]**.
    pub fn tribute_tax(&self, player: u8) -> f32 {
        assert!(usize::from(player) < crate::world::PLAYER_COUNT_MAX, "a player slot");
        let mut tax = TRIBUTE_TAX;
        if self.player(player).is_none() {
            return tax;
        }
        for (position, tech) in (0u16..).zip(self.rules.techs) {
            if !self.researched(player, position) {
                continue;
            }
            let sets = |e: &&Effect| e.kind == EFFECT_ATTRIBUTE && e.attribute == TRIBUTE_ATTRIBUTE;
            if let Some(effect) = self.rules.catalog.event(tech.research_event).filter(sets).last()
            {
                tax = effect.multiply;
            }
        }
        assert!(tax.is_finite(), "the effects' values are finite");
        tax
    }

    /// The rest of `TechEffectSetAreaEffect_005ba24b`: each of the player's living units of the
    /// class has its area effects made again (`CreateUnitAreaEffects_005f17af`). The beat reads
    /// them from the class (`World::apply_areas`), so all a new one starts without is the
    /// Houses the old one had counted (`EEAEMoraleFromBuildings`, `+0x1c`).
    fn remake_area_effects(&mut self, owner: u8, class: u16) {
        assert!(usize::from(class) < self.rules.classes.len(), "a class of the rules");
        for index in 0..self.unit_count {
            let unit = &mut self.units[crate::map::index(index)];
            if unit.alive && unit.owner == owner && unit.class == class {
                unit.houses = [0; 4];
                (unit.houses_placed, unit.houses_held) = (false, 0);
            }
        }
        assert!(crate::map::index(self.unit_count) <= self.units.len(), "units of the table");
    }

    /// Stores a changed class for `owner`, restamping sight and rescaling health of living
    /// units of that class when those change. The sight is of the units on the player's list
    /// (`+0x450`, 005ba810 and 005ba866; the civilization's 00669b7a), so one made this tick
    /// is passed over: it sees nothing until it is added (`crate::sight`); the health is of those waiting too (005ba9bb).
    pub(crate) fn replace_class(&mut self, owner: u8, class: u16, old: Class, new: Class) {
        let sight_changed = old.line_of_sight.to_bits() != new.line_of_sight.to_bits();
        let affected =
            |unit: &crate::units::Unit| unit.alive && unit.owner == owner && unit.class == class;
        for index in 0..self.unit_count {
            let sees = sight_changed && affected(&self.units[crate::map::index(index)]);
            if sees && !self.waits_to_be_added(index) {
                self.sight(index, false);
            }
        }
        let slot = usize::from(owner) * self.rules.classes.len() + usize::from(class);
        assert!(slot < self.stats.len());
        if old.maximum_velocity.to_bits() != new.maximum_velocity.to_bits() {
            self.hold_class_attitudes(owner, class);
        }
        self.stats[slot] = new;
        // Upgrade stat 0x13 widens the area effects' reach and marks them all to count again.
        if old.reach.0.to_bits() != new.reach.0.to_bits() {
            self.mark_houses(owner);
        }
        for index in 0..self.unit_count {
            let sees = sight_changed && affected(&self.units[crate::map::index(index)]);
            if sees && !self.waits_to_be_added(index) {
                self.sight(index, true);
            }
        }
        // Under the loading flag nothing is rescaled (`TechEffectChangeAttribute` 005ba67e, cases
        // 6 and 10): the ratios are converted once, at the end (`World::convert_loaded_ratios`).
        if !self.recording.loading {
            self.rescale_health(owner, class, (old.hit_points, new.hit_points), false);
        }
        assert_eq!(self.kind(owner, class).hit_points, new.hit_points);
    }

    /// Kind 19: every living unit of `owner` of class `from` becomes class `to`, keeping its
    /// share of health (`FUN_005ba59d`); what its buildings are making of `from` becomes `to`
    /// before ([`World::replace_in_production`]). When the player has any unit of `from` in its list,
    /// the class's upgrade queue moves to `to` first (`EEPlayer::RedirectUnitClass_00555e0b`).
    /// The units are converted in the list's order ([`World::owner_list`]), which decides who
    /// takes which new serial and bob phase.
    /// Returns the tech of `to` when a finished unit was converted between ticks and the
    /// player has not researched it: the new units' `AddUnit` researches it. While a tick runs
    /// their `AddUnit` waits for its end (`World::defer_added_research`).
    pub(crate) fn convert_units(&mut self, owner: u8, from: i32, to: i32) -> Option<u16> {
        let classes = self.rules.classes;
        let (Ok(from), Ok(to)) = (u16::try_from(from), u16::try_from(to)) else { return None };
        if !classes.get(usize::from(to)).is_some_and(|c| c.present) || from == to {
            return None;
        }
        let mut finished = false;
        // The levels bought of the old class come first, whether or not it makes or has a unit.
        self.inherit_levels(owner, from, to);
        // What its buildings make or have queued of the old class becomes the new one's first,
        // whether or not any unit of it stands.
        self.replace_in_production(owner, from, to);
        // `CountPlayerObjectsOfClass_006363cd` walks the player's list, the dead whose bodies
        // remain included; with none, the effect converts nothing and moves nothing. A unit made
        // or rebuilt this tick is not on the list yet.
        let listed = self
            .owned_units(owner)
            .any(|(index, unit)| unit.class == from && !self.waits_to_be_added(index));
        if listed {
            self.redirect_upgrades(owner, from, to);
        }
        let gate = classes[usize::from(from)].unit_class == crate::behavior::gates::GATE_CLASS;
        for _ in 0..self.unit_count {
            // The first left in the list: a converted unit is of `from` no more, so this is the
            // order of the list collected before the first one.
            let Some(index) = self.next_to_convert(owner, from) else { break };
            let mut unit = self.units[crate::map::index(index)];
            let (old, new) = (*self.kind(owner, from), *self.kind(owner, to));
            self.sight(index, false);
            // The new unit comes first (`ReplaceUnitForNewOwner_0062f2e5`): its bob phase and
            // serial, before a gate's other parts spend theirs (`World::rebuild_gate`).
            let complex = self.rebuild_as_new(index, owner, to);
            // A carrier was moved first (`crate::eviction`).
            let stood = &self.units[crate::map::index(index)];
            (unit.x, unit.y, unit.z) = (stood.x, stood.y, stood.z);
            // Its `CopyFrom` carries the attack timer to the new class's reload.
            self.carry_reload(index, (owner, from), (owner, to));
            self.rebuilt_from(index, &unit, to);
            self.passengers_handed(&unit, index);
            // `ReplaceUnitWithClass_0062f192` queues the pair (`crate::unit_swaps`) before the
            // class's slot 8 rebuilds a gate's other parts, each queueing its own.
            self.queue_replaced(&unit, index, complex);
            let converted = &mut self.units[crate::map::index(index)];
            assert!(classes[usize::from(to)].present);
            converted.class = to;
            // `ReplaceUnitWithClass_0062f192` sets the share rounded to the nearest, not up.
            assert_eq!(converted.sunk, 0, "one with hit points");
            converted.hit_points = crate::chains::replaced_health(
                converted.signed_hit_points(),
                old.hit_points,
                new.hit_points,
            );
            converted.order = Order::Idle;
            // Its `CopyFrom` clones the goals once the passengers are its own.
            self.unload_goals_copied(index);
            self.rostered(index);
            self.moved(index);
            self.rebuilt_afresh(index, &unit);
            self.sight(index, true);
            // `ReplaceUnitForNewOwner_0062f2e5` gains a finished building again, which moves
            // the units off its footprint (`crate::eviction`) and joins its towns; a gate's
            // parts are linked to it only after (`World::rebuild_gate`), so its walk is the
            // head's alone.
            self.rebuilt_gained_alone(index);
            // `ReplaceUnitWithClass_0062f192` ends by dropping the goals the new class cannot
            // keep (`EEComplexUnit::DropUnsuitedGoals` 005ede89).
            self.drop_unsuited_goals(index);
            if gate && crate::chains::heads_chain(&unit) {
                self.rebuild_gate(index, to);
            }
            self.fortress_passenger_rebuilt(&unit, to);
            // Then the old unit is killed, leaving its towns (`crate::rebuilt`).
            self.rebuilt_old_leaves_towns(index, unit);
            self.rebuilt_old_leaves_records(index, unit);
            self.keeper_rebuilt(index, &unit);
            self.rebuilt_old_unblocks(index, &unit);
            self.rebuilt_old_refunds(index, &unit);
            // The new unit's `AddUnit` researches `to`'s tech at the tick's end while one runs
            // (`World::list_pending`); between ticks, after this research, below.
            // It waits since it was made (`World::rebuild_as_new`).
            if !self.research_waits(index) {
                finished |= !unit.foundation;
            }
        }
        assert!(self.next_to_convert(owner, from).is_none(), "only chains' parts left");
        let tech_id = self.kind(owner, to).tech_id;
        let tech = self.rules.techs.binary_search_by_key(&tech_id, |t| t.id).ok();
        let tech = tech.map(|position| u16::try_from(position).expect("under TECH_COUNT_MAX"));
        tech.filter(|t| finished && !self.researched(owner, *t))
    }

    /// The first living unit of class `from` in `owner`'s list that [`World::convert_units`]
    /// converts: one with hit points (`TechEffectConvertUnits` 005ba59d asks for more than 0, so
    /// a building a repair left at 0 or below keeps its class, [`crate::units::Unit::spent`]).
    /// A unit with a container (`+0x1cc`) is a chain's part: its head's class rebuilds
    /// it (`EEUCGate::virtual_8` 00601fc5, `World::rebuild_gate`). One rebuilt this tick is not
    /// on the list `CountPlayerObjectsOfClass_006363cd` collects (`+0x450`) until its `AddUnit`:
    /// a second tech of the tick passes it over, and it keeps the class the first gave it.
    fn next_to_convert(&self, owner: u8, from: u16) -> Option<u32> {
        assert!(usize::from(from) < self.rules.classes.len(), "a class of the rules");
        let found = self.owner_list(owner).find(|index| {
            let unit = &self.units()[crate::map::index(*index)];
            let stands = unit.alive && unit.hit_points > 0;
            let left = stands && unit.class == from && unit.container == 0;
            left && !self.waits_to_be_added(*index)
        });
        assert!(found.is_none_or(|index| index < self.unit_count), "a unit of the table");
        found
    }
}

/// The attributes of `FUN_005ba67e` beyond attack, reload, range, sight, hit points, speed,
/// armour and gather times (`notes/economy.md` 5.3): 5 area effect, 10 flight time, 11 hero
/// morale, 36 and 37 the conversion flags (set), 40 the first area effect (the effect's id,
/// `FUN_005ba24b`) and 41 mana regeneration. False for an attribute the port leaves alone.
fn change_power(changed: &mut Class, base: &Class, effect: &Effect) -> bool {
    let whole = |current: u32, base: u32| {
        u32::try_from(int_change(i64::from(current), i64::from(base), effect, true).max(0))
            .unwrap_or(u32::MAX)
    };
    match effect.attribute {
        5 => changed.area_effect = float_change(changed.area_effect, base.area_effect, effect),
        10 => {
            changed.flight_milliseconds =
                whole(changed.flight_milliseconds, base.flight_milliseconds);
        }
        11 => changed.hero_morale = float_change(changed.hero_morale, base.hero_morale, effect),
        36 => changed.converts_priests = true,
        37 => changed.converts_buildings = true,
        40 => changed.area_effects[0] = effect.area_effect,
        41 => {
            changed.mana_regeneration = whole(changed.mana_regeneration, base.mana_regeneration);
        }
        _ => return false,
    }
    assert!(changed.area_effect.is_finite(), "a reach");
    assert!(changed.hero_morale.is_finite(), "a morale");
    assert!(effect.attribute != 40 || changed.area_effects[0] == effect.area_effect);
    true
}

/// A float stat after an effect: `add`, else `base × multiply` added, else `set`, else 0.
/// The product is added on the stack (`FUN_005b9e98`: `fmul`, `fadd`), rounded once.
fn float_change(current: f32, base: f32, effect: &Effect) -> f32 {
    assert!(current.is_finite(), "a finite stat before an effect");
    assert!(base.is_finite(), "a finite base stat");
    let changed = if effect.add != 0.0 {
        current + effect.add
    } else if effect.multiply != 0.0 {
        (X87::load(base) * effect.multiply + current).store()
    } else {
        effect.set
    };
    assert!(changed.is_finite());
    changed
}

/// An integer stat after an effect, truncating as the original does (`FUN_005b9ee6`; gather
/// times, `FUN_005baf8f`, leave out the 0.0001). An added or set value is `_ftol` of the
/// stored float, which `as` truncates the same way in range; a multiplied one is `fild` the
/// base, `fmul` the factor and `fadd` the nudge, `_ftol` of the unrounded result (005b9f18,
/// 005bafd5).
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    reason = "truncation toward zero is the rule; a base below 2^40 is exact in a double"
)]
fn int_change(current: i64, base: i64, effect: &Effect, nudge: bool) -> i64 {
    assert!(base.unsigned_abs() < 1 << 40, "a base stat in range");
    let changed = if effect.add != 0.0 {
        current + effect.add as i64
    } else if effect.multiply != 0.0 {
        let product = X87::load_double(base as f64) * effect.multiply;
        let fraction = if nudge { product + 0.0001f32 } else { product };
        current + i64::from(fraction.truncate())
    } else {
        effect.set as i64
    };
    assert!(changed.unsigned_abs() < 1 << 40);
    changed
}

#[cfg(test)]
mod tests {
    extern crate std;
    use crate::units::Item;
    use crate::world::tests::Fixture;

    /// A multiplied float effect is rounded once (`FUN_005b9e98`: `fmul`, `fadd`): 47 and 0.35
    /// of it is one last place above the sum of the rounded product.
    #[test]
    fn a_multiplied_stat_is_rounded_once() {
        let effect = crate::effects::Effect { multiply: 0.35, ..crate::effects::Effect::default() };
        let rounded = 47.0f32 * 0.35 + 47.0;
        let changed = super::float_change(47.0, 47.0, &effect);
        assert_eq!(changed.to_bits(), rounded.to_bits() + 1, "{changed} {rounded}");
    }

    /// With a population limit of 20 and one player besides nature, its cap is 20; a
    /// civilization power in slot 21 worth 0.25 adds trunc(20 × 0.25 + 0.5) = 5, and a tech
    /// effect on attribute 23 adding 5 adds 5 more, once each however many classes there are.
    #[test]
    fn population_bonuses_raise_the_cap() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(5);
        world.set_population_limit(20);
        assert_eq!(world.population_cap(1), Some(20));
        let mut category = crate::civilization::Category::default();
        category.values[20] = 0.25;
        let power = crate::civilization::Power { category: 0, slot: 21 };
        world.apply_civilization(1, core::iter::once(power), &[category]);
        assert_eq!(world.population_cap(1), Some(25), "the civilization's share");
        let effect = crate::effects::Effect {
            kind: super::EFFECT_ATTRIBUTE,
            attribute: super::POPULATION_CAP,
            add: 5.0,
            ..crate::effects::Effect::default()
        };
        world.apply_effect(1, 0, &effect);
        assert_eq!(world.population_cap(1), Some(30), "and the tech's five");
        assert_eq!(world.population_cap(0), Some(20), "the world's slot is untouched");
    }

    /// A hit point power and a tech's hit point effect are scaled with the class: under a factor
    /// of −0.5 a class of 100 that starts at 50 gains 25 of a power worth 0.5 (0066a078), and
    /// then 10 of an effect that multiplies by 0.2 (005ba8e6); player 2, with neither, keeps 50.
    #[test]
    fn powers_and_effects_on_hit_points_take_the_variants_share() {
        let mut fixture = Fixture::new();
        fixture.players = 3;
        fixture.classes[1].hit_points = 100;
        let mut sets = std::vec![[0u64; crate::effects::SET_WORDS]; 142];
        sets[141][0] = 1 << 1;
        fixture.sets = sets;
        let mut world = fixture.world(5);
        let mut variant = crate::variant::Variant::NEUTRAL;
        (variant.unit_set_factors[0], variant.unit_sets[0]) = (-0.5, 141);
        world.set_variant(variant);
        world.start_variant_hit_points(false);
        let mut category = crate::civilization::Category { unit_set: 141, ..Default::default() };
        category.values[1] = 0.5;
        let power = crate::civilization::Power { category: 0, slot: 2 };
        assert_eq!(world.apply_civilization(1, core::iter::once(power), &[category]), 1);
        assert_eq!(world.kind(1, 1).hit_points, 75, "half of the power's 50");
        let effect = crate::effects::Effect {
            kind: super::EFFECT_ATTRIBUTE,
            attribute: 6,
            multiply: 0.2,
            object: 1,
            ..crate::effects::Effect::default()
        };
        world.apply_effect(1, 0, &effect);
        assert_eq!(world.kind(1, 1).hit_points, 85, "a fifth of the halved base");
        assert_eq!(world.kind(2, 1).hit_points, 50, "another player's, as it started");
    }

    /// A maximum's change rescales what is left through a float (005ba976): a share just over a
    /// whole number, within the float's precision, is that number, where exact arithmetic
    /// rounds it up.
    #[test]
    fn a_share_is_stored_before_it_is_rounded_up() {
        use crate::upgrades::share_raised;
        assert_eq!(share_raised(25, (50, 55)), 28, "27.5 up");
        assert_eq!(share_raised(100, (300, 600)), 200, "an exact share");
        assert_eq!(share_raised(4001, (5000, 6001)), 4802, "4802.0002 is stored as 4802");
        assert_eq!((4001u64 * 6001).div_ceil(5000), 4803, "exactly rounded up");
        assert_eq!(share_raised(1, (1000, 10)), 1, "at least what rounds up");
    }

    /// A hit point tech leaves a site still being built as its builders left it (`+0x340` clear,
    /// 005ba96d), and a flight time tech gives each airplane its share of the new time rounded
    /// up, one with none left none (005baafe to 005bab4a); neither touches a unit while a file
    /// loads (`DAT_00918e98`).
    #[test]
    fn a_tech_rescales_finished_units_and_flights() {
        for loading in [false, true] {
            let mut fixture = Fixture::new();
            fixture.classes[1].hit_points = 100;
            fixture.classes[1].flight_milliseconds = 30_000;
            let mut world = fixture.world(5);
            let ids = [50, 50, 0].map(|_| world.spawn(1, 1, 5.5, 5.5, Some(50)).unwrap());
            let slots = ids.map(|id| world.index_of(id).unwrap());
            world.unit_mut(slots[1]).foundation = true;
            for (slot, left) in slots.into_iter().zip([10_001, 20_000, 0]) {
                world.unit_mut(slot).flight_milliseconds = left;
            }
            world.recording.loading = loading;
            for attribute in [6, 10] {
                let effect = crate::effects::Effect {
                    kind: super::EFFECT_ATTRIBUTE,
                    attribute,
                    multiply: 0.25,
                    object: 1,
                    ..crate::effects::Effect::default()
                };
                world.apply_effect(1, 0, &effect);
            }
            let kind = world.kind(1, 1);
            assert_eq!((kind.hit_points, kind.flight_milliseconds), (125, 37_500));
            let left = ids.map(|id| {
                let unit = world.unit(id).unwrap();
                (unit.hit_points, unit.flight_milliseconds)
            });
            if loading {
                assert_eq!(left, [(50, 10_001), (50, 20_000), (50, 0)], "as the file has them");
            } else {
                assert_eq!(left, [(63, 12_502), (50, 25_000), (63, 0)], "rounded up");
            }
        }
    }

    /// A convert-units effect from fighters (1) to citizens (2) carries the fighters' upgrade
    /// queue, its levels and the head's time, over to the citizens and empties the fighters'
    /// (`RedirectUnitClass_00555e0b`); with no fighter in the player's list nothing moves.
    #[test]
    fn converting_units_moves_their_upgrade_queue() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(5);
        let queue = |world: &mut crate::world::World<'_>, class| {
            let stats = world.stats_mut(1, class);
            (stats.upgrade_queue, stats.upgrade_queued, stats.upgrade_milliseconds) =
                ([3, 0, 7, 0, 0, 0, 0, 0, 0, 0], 3, 1250.0);
        };
        queue(&mut world, 1);
        world.convert_units(1, 1, 2);
        assert_eq!(world.kind(1, 2).upgrade_queued, 0, "no fighter, nothing moved");
        assert_eq!(world.kind(1, 1).upgrade_queued, 3, "the fighters keep theirs");
        let fighter = world.spawn(1, 1, 3.5, 3.5, None).unwrap();
        let slot = world.index_of(fighter).unwrap();
        world.convert_units(1, 1, 2);
        let citizen = *world.kind(1, 2);
        assert_eq!(world.units()[slot as usize].class, 2, "the fighter converted");
        assert_eq!(citizen.upgrade_queue[..4], [3, 0, 7, 0], "the levels moved in order");
        assert_eq!((citizen.upgrade_queued, citizen.upgrade_milliseconds), (3, 1250.0), "and time");
        let emptied = *world.kind(1, 1);
        assert_eq!((emptied.upgrade_queued, emptied.upgrade_milliseconds), (0, 0.0), "erased");
        assert_eq!(world.kind(2, 2).upgrade_queued, 0, "another player's are its own");
    }

    /// A tech converting a gate's class (kind 19, `TechEffectConvertUnits` 005ba59d) converts
    /// the head, and the gate class's slot 8 (`EEUCGate::virtual_8` 00601fc5) rebuilds the four
    /// other parts in the new class: parts 0 and 1 with their own share of health rounded to the
    /// nearest (`ReplaceUnitWithClass_0062f192`), parts 3 and 4, killed with the old parts 1 and
    /// 0 before them (005ed43f), with 1 hit point (NeoEE, mixed game 5002), the chain unchanged, the posts Idle and the doors
    /// in the head's action (here Open, though they were Closed). Checked part by part.
    #[test]
    fn converting_a_gate_rebuilds_its_parts_in_the_new_class() {
        use crate::behavior::gate;
        use crate::behavior::gates::tests::{GATE, gate_at, with_gate};
        with_gate(|world| {
            let parts = gate_at(world, 1, (6, 5));
            let slot =
                |world: &crate::world::World<'_>, p: usize| world.index_of(parts[p]).unwrap();
            let post = slot(world, 0);
            world.unit_mut(post).hit_points = 333;
            let head = slot(world, 2);
            world.unit_mut(head).action = gate::OPEN;
            let slots: [u32; 5] = core::array::from_fn(|p| slot(world, p));
            // The links as slots: the ids change, each part being a new unit.
            let linked = |world: &crate::world::World<'_>, s: u32| {
                let unit = world.units()[s as usize];
                let at =
                    |link| crate::chains::linked_id(link).map(|id| world.index_of(id).unwrap());
                (at(unit.container), at(unit.next))
            };
            let links: [(Option<u32>, Option<u32>); 5] =
                core::array::from_fn(|p| linked(world, slots[p]));
            let (old, new) = (world.kind(1, GATE).hit_points, world.kind(1, GATE + 1).hit_points);
            let before: [i64; 5] =
                core::array::from_fn(|p| world.unit(parts[p]).unwrap().signed_hit_points());
            world.convert_units(1, i32::from(GATE), i32::from(GATE + 1));
            for p in 0..parts.len() {
                let unit = world.units()[slots[p] as usize];
                assert_eq!(unit.class, GATE + 1, "part {p} converted");
                assert_eq!(linked(world, slots[p]), links[p], "part {p} linked as before");
                let own = crate::chains::replaced_health(before[p], old, new);
                let health = if p >= 3 { 1 } else { own };
                assert_eq!(unit.hit_points, health, "part {p}'s health");
            }
            assert_eq!(world.units()[slots[0] as usize].hit_points, 666, "twice its 333");
            let actions: [u16; 5] =
                core::array::from_fn(|p| world.units()[slots[p] as usize].action);
            let idle = crate::behavior::action::IDLE;
            assert_eq!(actions, [idle, gate::OPEN, gate::OPEN, gate::OPEN, idle]);
        });
    }

    /// Two citizens (class 2) wait in a town center (class 4), one in production, beside a
    /// fighter: converting citizens to class 3, with none standing, turns both items and leaves
    /// the order, the time left, the fighter, what was paid and another player's queue.
    #[test]
    fn a_converted_class_waiting_in_a_building_is_converted_there() {
        use crate::units::Item;
        let mut fixture = Fixture::new();
        let mut world = fixture.world(5);
        let mine = world.spawn(1, 4, 7.5, 6.5, None).unwrap();
        let theirs = world.spawn(0, 4, 3.5, 3.5, None).unwrap();
        for building in [mine, theirs] {
            let index = world.index_of(building).unwrap();
            for (at, class) in [2u16, 1, 2].into_iter().enumerate() {
                world.queue_insert(index, at, Item::Unit(class));
            }
            world.unit_mut(index).production_milliseconds = 700;
        }
        let paid = world.players[1].stockpile;
        world.convert_units(1, 2, 3);
        let queue = |id| world.queue(world.unit(id).unwrap()).to_vec();
        assert_eq!(queue(mine), [Item::Unit(3), Item::Unit(1), Item::Unit(3)]);
        assert_eq!(queue(theirs), [Item::Unit(2), Item::Unit(1), Item::Unit(2)]);
        assert_eq!(world.unit(mine).unwrap().production_milliseconds, 700, "the time left");
        assert_eq!(world.players[1].stockpile, paid, "nothing paid or given back");
    }

    /// A town center made anew in the tick is not on its player's list until the tick's end, where
    /// `CountPlayerObjectsOfClass_006363cd` looks for the makers (0062f0e8): the old one it finds is
    /// dead, so the citizen copied to the new one's queue stays a citizen. One that stood
    /// through the tick has its citizen converted.
    #[test]
    fn a_building_made_anew_keeps_what_it_makes() {
        use crate::units::Item;
        let mut fixture = Fixture::new();
        let mut world = fixture.world(5);
        let halls = [7.5, 3.5].map(|x| {
            let id = world.spawn(1, 4, x, 6.5, None).unwrap();
            let index = world.index_of(id).unwrap();
            world.queue_insert(index, 0, Item::Unit(2));
            index
        });
        world.added.ticking = true;
        for class in [1, 4] {
            world.upgrade_garrison(halls[0], class);
        }
        world.convert_units(1, 2, 3);
        let first = |at: u32| world.queue(&world.units()[at as usize]).first().copied();
        assert_eq!(first(halls[0]), Some(Item::Unit(2)), "made anew this tick");
        assert_eq!(first(halls[1]), Some(Item::Unit(3)), "on the list");
    }

    /// A unit a tech converts is a new unit in the original (`ReplaceUnitWithClass_0062f192`
    /// through the class factory): the port keeps it in place but spends its owner's next
    /// serial (which it takes as its id only in play, `crate::rebuilt`) and the bob phase's draw,
    /// so the next unit made has the id after it and the generator stands one step on. Checked against a world that converts nothing.
    #[test]
    fn a_converted_unit_spends_a_serial_and_a_draw() {
        let run = |convert: bool| {
            let mut fixture = Fixture::new();
            let mut world = fixture.world(5);
            let fighter = world.spawn(1, 1, 5.5, 5.5, None).unwrap();
            let state = world.random_state();
            if convert {
                world.convert_units(1, 1, 2);
                assert_eq!(world.unit(fighter).unwrap().class, 2, "converted in place");
            }
            let next = world.spawn(1, 1, 7.5, 7.5, None).unwrap();
            (next - fighter, world.random_state() != state)
        };
        assert_eq!(run(false), (1, false), "the next serial, no draw");
        assert_eq!(run(true), (2, true), "a serial and a draw spent between them");
    }

    /// Units are converted in their player's list's order, not the order they were made in
    /// (005ba59d collects the list first): of two fighters with serials 1 and 128, the second
    /// is ahead in the list (bucket 0), so it takes the lower of the two new serials.
    #[test]
    fn units_convert_in_the_list_s_order() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(5);
        let [first, second, third] = [(0u32, 3.5), (1, 7.5), (128, 11.5)].map(|(serial, x)| {
            let id = 1 << 24 | serial;
            world.spawn_with_id(1, 1, (x, 5.5), None, id).unwrap();
            world.index_of(id).unwrap()
        });
        assert!(first < second && second < third, "made in this order");
        let listed: std::vec::Vec<u32> = world.owner_list(1).collect();
        assert_eq!(listed, [first, third, second], "a bucket holds 0 and 128");
        world.added.ticking = true;
        world.convert_units(1, 1, 2);
        let id = |index: u32| world.units()[index as usize].id;
        assert_eq!(id(first) + 1, id(third), "the list's second converted second");
        assert_eq!(id(third) + 1, id(second), "and its last last");
    }

    /// A tech converting a selected unit in play (`TechEffectConvertUnits` 005ba59d →
    /// `ReplaceUnitWithClass_0062f192`) queues the pair, so at the tick's end the converted
    /// unit is selected in the old one's place (`EEPlayer::ReplaceUnitsInGroups` 00558fa5);
    /// outside a tick it keeps its id and queues nothing.
    #[test]
    fn a_converted_unit_stays_selected() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(5);
        let fighter = world.spawn(1, 1, 5.5, 5.5, None).unwrap();
        world.order_select(1, fighter, true);
        world.convert_units(1, 1, 2);
        assert!(world.queued_unit_swaps().is_empty(), "the set-up keeps the id");
        world.convert_units(1, 2, 1);
        world.added.ticking = true;
        world.convert_units(1, 1, 2);
        assert!(world.index_of(fighter).is_none(), "the old id is gone");
        let new = world.queued_unit_swaps()[0].1;
        assert_eq!(world.queued_unit_swaps(), &[(fighter, new)], "queued");
        world.add_pending_units();
        world.added.ticking = false;
        world.apply_unit_swaps();
        assert_eq!(world.moves.selected.of(1), &[new], "selected in its place");
        assert_eq!(world.unit(new).unwrap().class, 2, "the converted unit");
    }

    /// With citizens (2) made a limited unit, a town center queues one; a second is refused
    /// while the first waits in production, and again once it stands alive, as the player's
    /// limit is one; the limited count sees each (`FUN_005e8908`, `GetLimitedUnitCount`).
    #[test]
    fn one_limited_unit_at_a_time() {
        let mut fixture = Fixture::new();
        fixture.classes[2].unit_kind = crate::units::LIMITED_UNIT_KIND;
        let mut world = fixture.world(5);
        world.set_stockpile(1, [0, 0, 500, 500, 500, 500, 500]);
        let center = world.spawn(1, 4, 3.5, 3.5, None).unwrap();
        world.order_train(1, center, 2);
        assert_eq!(world.unit(center).unwrap().queue_length, 1, "the first is queued");
        assert_eq!(world.limited_units(1, false, true), 1, "one in production");
        world.order_train(1, center, 2);
        assert_eq!(world.unit(center).unwrap().queue_length, 1, "a second is refused");
        world.order_dequeue(1, center, 9000);
        world.spawn(1, 2, 8.5, 8.5, None).unwrap();
        assert_eq!(world.limited_units(1, true, false), 1, "one alive");
        world.order_train(1, center, 2);
        assert_eq!(world.unit(center).unwrap().queue_length, 0, "refused while one lives");
        assert_eq!(world.limited_units(2, true, true), 0, "another player has none");
        // One made while a tick runs is counted when its player adds it, at the tick's end
        // (`OnUnitGained` 0055c315).
        world.added.ticking = true;
        world.spawn(1, 2, 9.5, 8.5, None).unwrap();
        assert_eq!(world.limited_units(1, true, false), 1, "not counted yet");
        world.add_pending_units();
        world.added.ticking = false;
        assert_eq!(world.limited_units(1, true, false), 2, "added");
    }

    /// A town center made another class while it makes a limited unit: the new building goes on
    /// with it, but the player's count of limited units in production has lost it (the old
    /// building's `Invalidate` 005e91c3 through 005f077c), so another may be queued. As the
    /// first is taken back, the count stays at 0, and the second is lost to it too.
    #[test]
    fn a_rebuilt_producer_loses_its_limited_unit_from_the_count() {
        let mut fixture = Fixture::new();
        fixture.classes[2].unit_kind = crate::units::LIMITED_UNIT_KIND;
        let mut world = fixture.world(5);
        world.set_stockpile(1, [0, 0, 500, 500, 500, 500, 500]);
        let center = world.spawn(1, 4, 3.5, 3.5, None).unwrap();
        world.order_train(1, center, 2);
        world.step();
        let index = world.index_of(center).unwrap();
        assert!(world.units()[crate::map::index(index)].production_milliseconds > 0, "in hand");
        assert_eq!(world.limited_units(1, false, true), 1);
        let old = world.units()[crate::map::index(index)];
        world.added.ticking = true;
        world.rebuilt_from(index, &old, 4);
        world.added.ticking = false;
        assert_eq!(world.limited_units(1, false, true), 0, "lost to the count");
        world.order_train(1, center, 2);
        assert_eq!(world.unit(center).unwrap().queue_length, 2, "another is queued");
        assert_eq!(world.limited_units(1, false, true), 1);
        world.queue_remove(index, 0);
        assert_eq!(world.limited_units(1, false, true), 0, "lost with the first");
        world.queue_clear(index);
        world.queue_insert(index, 0, Item::Unit(2));
        assert_eq!(world.limited_units(1, false, true), 1, "nothing left to lose");
    }

    /// A queued limited unit starts only while none lives (`StartNextProduction` 005ef9ff,
    /// `CanBuildTech` mode 2): a citizen (made limited) is queued, then one appears before its
    /// production starts; the queued one waits at the front without a timer, and starts once
    /// the living one dies. Two worlds agree.
    #[test]
    fn a_limited_unit_waits_to_start() {
        let mut sums = [0u64; 2];
        for sum in &mut sums {
            let mut fixture = Fixture::new();
            fixture.classes[2].unit_kind = crate::units::LIMITED_UNIT_KIND;
            let mut world = fixture.world(5);
            world.set_stockpile(1, [0, 0, 500, 500, 500, 500, 500]);
            let center = world.spawn(1, 4, 5.5, 5.5, None).unwrap();
            world.order_train(1, center, 2);
            let living = world.spawn(1, 2, 8.5, 6.5, None).unwrap();
            for _ in 0..5 {
                world.step();
            }
            let waiting = world.unit(center).unwrap();
            assert_eq!((waiting.queue_length, waiting.production_milliseconds), (1, 0), "waits");
            let index = world.index_of(living).unwrap();
            world.unit_mut(index).hit_points = 0;
            world.kill(index);
            world.step();
            assert!(world.unit(center).unwrap().production_milliseconds > 0, "started");
            *sum = world.checksum();
        }
        assert_eq!(sums[0], sums[1], "deterministic");
    }

    /// A unit held in a fortress (unit class 29) leaves its owner's population; one carried
    /// by any other holder still counts, as one on the map does (005554fb).
    #[test]
    fn only_a_fortress_takes_units_out_of_the_population() {
        let mut fixture = Fixture::new();
        fixture.classes[1].population = 1;
        fixture.classes[4].unit_class = crate::units::FORTRESS_UNIT_CLASS;
        let mut world = fixture.world(5);
        let fortress = world.spawn(1, 4, 3.5, 3.5, None).unwrap();
        let other = world.spawn(1, 3, 6.5, 6.5, None).unwrap();
        let fighter = world.spawn(1, 1, 8.5, 8.5, None).unwrap();
        assert_eq!(world.population_used(1), 1, "on the map");
        let index = world.index_of(fighter).unwrap();
        let hold = |world: &mut crate::world::World<'_>, transport| {
            let unit = &mut world.units[crate::map::index(index)];
            (unit.held, unit.ferry) = (true, crate::transport::Ferry::Carried { transport });
        };
        hold(&mut world, other);
        assert_eq!(world.population_used(1), 1, "carried by a holder that is no fortress");
        hold(&mut world, fortress);
        assert_eq!(world.population_used(1), 0, "held in a fortress");
        // `CountPopulation` (00556e11) adds it back only with its second flag.
        assert_eq!(world.count_population(1, true, false), 0, "out of +0xb10");
        assert_eq!(world.count_population(1, false, true), 1, "the Fortress's term");
    }

    /// A scenario trigger setting the population to 50 makes the cap 50 whatever the share;
    /// adding 10 makes it 60, subtracting 5, 55.
    #[test]
    fn triggers_set_the_population() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(5);
        world.set_population_limit(20);
        world.change_population(1, true, 50);
        assert_eq!(world.population_cap(1), Some(50), "set");
        world.change_population(1, false, 10);
        assert_eq!(world.population_cap(1), Some(60), "added");
        world.change_population(1, false, -5);
        assert_eq!(world.population_cap(1), Some(55), "taken away");
    }

    /// A scenario's tech tree disables tech 9950: 9951, which needs it, is disabled with it,
    /// 9953 is not; the editor-only 9952 opens to the player once the tree is applied.
    #[test]
    fn scenarios_disable_techs_and_open_editor_ones() {
        let mut fixture = Fixture::new();
        let tech = |id, editor_only, prerequisite| crate::techs::Tech {
            id,
            editor_only,
            prerequisites: [prerequisite, 0, 0, 0],
            ..crate::techs::Tech::default()
        };
        fixture.techs.extend([
            tech(9950, false, 0),
            tech(9951, false, 9950),
            tech(9952, true, 0),
            tech(9953, false, 0),
        ]);
        let mut world = fixture.world(5);
        let find =
            |w: &crate::world::World<'_>, id| *w.techs().iter().find(|t| t.id == id).unwrap();
        assert!(!world.available(1, &find(&world, 9952)), "editor-only techs are closed at first");
        world.apply_disabled_techs(1, core::iter::once(9950));
        assert!(world.tech_disabled(1, 9950) && world.tech_disabled(1, 9951), "and what needs it");
        assert!(!world.tech_disabled(1, 9953) && world.available(1, &find(&world, 9953)));
        assert!(!world.available(1, &find(&world, 9950)), "a disabled tech is not available");
        assert!(world.available(1, &find(&world, 9952)), "editor-only techs open");
        assert!(!world.tech_disabled(2, 9950), "another player's tree is its own");
    }

    /// `EEPlayer::AddUnit` (005549d1): a unit added finished researches its class's tech
    /// through the tree's slot 4, once, a counting tech counting toward the next epoch with
    /// every unit added, within the highest epoch (005bc4b6 counts on 2 as on 0); a foundation,
    /// added unfinished, researches nothing. Two runs agree.
    #[test]
    fn finished_units_research_their_class_tech() {
        let run = || {
            let mut fixture = Fixture::new();
            let made = crate::techs::Tech {
                id: 9970,
                object: 1,
                counts_toward_next_epoch: true,
                ..crate::techs::Tech::default()
            };
            let at = fixture.techs.partition_point(|t| t.id < 9970);
            fixture.techs.insert(at, made);
            fixture.classes[1].tech_id = 9970;
            fixture.players = 3;
            let mut world = fixture.world(5);
            let position =
                u16::try_from(world.techs().iter().position(|t| t.id == 9970).expect("the tech"))
                    .unwrap();
            let next = usize::from(world.player_state(1).epoch) + 1;
            let before = world.player_state(1).epoch_progress[next];
            world.spawn_foundation(2, 1, (5.5, 6.5)).unwrap();
            assert!(!world.researched(2, position), "a foundation researches nothing");
            world.spawn(1, 1, 4.5, 6.5, None).unwrap();
            assert!(world.researched(1, position), "the class's tech researched");
            let counted = world.player_state(1).epoch_progress[next];
            world.spawn(1, 1, 6.5, 6.5, None).unwrap();
            let again = world.player_state(1).epoch_progress[next];
            assert_eq!(again - counted, counted - before, "the second counts as the first did");
            assert!(counted == before + 1 || next > usize::from(world.highest_epoch(1)));
            world.step();
            (counted, world.checksum())
        };
        assert_eq!(run(), run(), "two runs agree");
    }

    /// `EEPlayer::AddUnit` (005549d1) runs at the tick's end for a unit made in play
    /// (`RTSPlayer::AddPendingUnits` 0055f8bb): a unit spawned, or given to another player,
    /// while a tick runs researches its class's tech only when the tick's end lists it, and
    /// its new owner's for one given away.
    #[test]
    fn units_added_in_a_tick_research_at_its_end() {
        let mut fixture = Fixture::new();
        let made = crate::techs::Tech { id: 9970, object: 1, ..crate::techs::Tech::default() };
        let at = fixture.techs.partition_point(|t| t.id < 9970);
        fixture.techs.insert(at, made);
        fixture.classes[1].tech_id = 9970;
        fixture.players = 3;
        let mut world = fixture.world(5);
        let position =
            u16::try_from(world.techs().iter().position(|t| t.id == 9970).expect("the tech"))
                .unwrap();
        world.added.ticking = true;
        world.spawn(1, 1, 4.5, 6.5, None).unwrap();
        assert!(!world.researched(1, position), "not until the tick's end");
        world.list_pending();
        assert!(world.researched(1, position), "researched as it is listed");
        world.added.ticking = false;
        let given = world.spawn(1, 1, 6.5, 6.5, None).unwrap();
        world.added.ticking = true;
        let index = world.index_of(given).unwrap();
        world.set_owner(index, 2);
        assert!(!world.researched(2, position), "the new owner waits for the tick's end");
        world.list_pending();
        world.added.ticking = false;
        assert!(world.researched(2, position), "the new owner's tree");
    }

    /// The tree's slot 4 (005bc4b6) goes through the node's slot 6 (`MarkResearched` 005bf335),
    /// which answers 9, researching and counting nothing, for a tech disabled for the player
    /// (`+0x1e`) and for one whose node is not available (`+6`) in the tree asked, a builder's
    /// that is not the building's owner; and a tech disabled while it was made is not
    /// researched as it comes out.
    #[test]
    fn a_tree_that_shuts_a_tech_does_not_research_it() {
        let mut fixture = Fixture::new();
        let tech = crate::techs::Tech {
            id: 9971,
            counts_toward_next_epoch: true,
            ..crate::techs::Tech::default()
        };
        let at = fixture.techs.partition_point(|t| t.id < 9971);
        fixture.techs.insert(at, tech);
        fixture.classes[4].tech_id = 9971;
        let mut world = fixture.world(5);
        let position =
            u16::try_from(world.techs().iter().position(|t| t.id == 9971).unwrap()).unwrap();
        let next = usize::from(world.player_state(1).epoch) + 1;
        let before = world.player_state(1).epoch_progress[next];
        world.set_tech_disabled(1, 9971, true, false);
        world.spawn(1, 4, 6.5, 6.5, None).unwrap();
        assert!(!world.researched(1, position), "a disabled class's unit researches nothing");
        world.finish_research(1, position);
        assert!(!world.researched(1, position), "nor does its production");
        assert_eq!(world.player_state(1).epoch_progress[next], before, "nothing counted");
        // Disabled is asked before researched (005bf35c, 005bf362): nothing counts again.
        world.set_tech_disabled(1, 9971, false, false);
        world.mark_tech_node_available(1, position);
        world.finish_research(1, position);
        assert!(world.researched(1, position), "enabled, it is researched");
        let counted = world.player_state(1).epoch_progress[next];
        world.set_tech_disabled(1, 9971, true, false);
        world.spawn(1, 4, 6.5, 6.5, None).unwrap();
        assert_eq!(world.player_state(1).epoch_progress[next], counted, "not counted again");
        // Another player's building: that tree's node has never been made available.
        world.tech_nodes[2] = crate::tech_nodes::TechNodes::EMPTY;
        let mut other = *world.unit(world.units()[0].id).unwrap();
        other.class = 4;
        assert!(!world.research_class_tech(2, &other), "not available there");
        world.mark_tech_node_available(2, position);
        assert!(world.research_class_tech(2, &other), "available, it is researched");
    }

    /// A free research (effect kind 10, `TechEffectResearchTech` 005baedd) is node slot 6
    /// (`MarkResearched` 005bf335): a counting tech it names is researched only once its node
    /// is available (`+6`), and then does not count toward the next epoch.
    #[test]
    fn a_free_research_is_slot_six() {
        let mut fixture = Fixture::new();
        let freed = crate::techs::Tech {
            id: 9971,
            counts_toward_next_epoch: true,
            ..crate::techs::Tech::default()
        };
        let at = fixture.techs.partition_point(|t| t.id < 9971);
        fixture.techs.insert(at, freed);
        let mut world = fixture.world(5);
        let position =
            u16::try_from(world.techs().iter().position(|t| t.id == 9971).unwrap()).unwrap();
        let effect = crate::effects::Effect {
            kind: super::EFFECT_RESEARCH,
            tech_id: 9971,
            ..crate::effects::Effect::default()
        };
        world.tech_nodes[1] = crate::tech_nodes::TechNodes::EMPTY;
        assert_eq!(world.apply_effect(1, 0, &effect), None, "not available, not taken");
        world.mark_tech_node_available(1, position);
        assert_eq!(world.apply_effect(1, 0, &effect), Some((position, false)), "not counting");
        let next = usize::from(world.player_state(1).epoch) + 1;
        let before = world.player_state(1).epoch_progress[next];
        world.complete_research_counted(1, position, false);
        assert_eq!(world.player_state(1).epoch_progress[next], before, "nothing counted");
        assert_eq!(world.apply_effect(1, 0, &effect), None, "researched: slot 6 returns 2");
    }

    /// A kind 11 effect (`TechEffectPlaySound` 005baebf) researches nothing and leaves its
    /// sound's position for the interface, once; one with no sound (-1) leaves none.
    #[test]
    fn a_sound_effect_leaves_its_sound_for_the_interface() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(5);
        let sound = |sound| crate::effects::Effect {
            kind: crate::tech_sound::EFFECT_PLAY_SOUND,
            sound,
            ..crate::effects::Effect::default()
        };
        assert_eq!(world.apply_effect(1, 0, &sound(300)), None, "nothing researched");
        assert_eq!(world.apply_effect(1, 0, &sound(-1)), None, "nothing researched");
        assert_eq!(world.take_tech_sounds().positions(), &[300], "none for -1");
        assert!(world.take_tech_sounds().positions().is_empty(), "taken once");
    }

    /// A scenario's obsolete list makes tech 9960 unavailable, while 9961, which needs it, is
    /// left as it was.
    #[test]
    fn obsolete_techs_stand_alone() {
        let mut fixture = Fixture::new();
        let tech = |id, prerequisite| crate::techs::Tech {
            id,
            prerequisites: [prerequisite, 0, 0, 0],
            ..crate::techs::Tech::default()
        };
        fixture.techs.extend([tech(9960, 0), tech(9961, 9960)]);
        let mut world = fixture.world(5);
        world.apply_obsolete_techs(1, core::iter::once(9960));
        assert!(world.tech_obsolete(1, 9960), "obsolete");
        assert!(!world.tech_disabled(1, 9960), "obsolete, not disabled");
        let find = |id| *crate::techs::find(world.techs(), id).unwrap();
        assert!(!world.available(1, &find(9960)), "an obsolete tech is not offered");
        assert!(!world.tech_obsolete(1, 9961), "what needs it is untouched");
    }

    /// A tech whose end epoch is 1 (as the Rock Thrower's is) is still offered in epoch 1 and
    /// obsolete only from epoch 2: `ObsoleteExpiredTechs` (005bdc1d) tests `end < current`.
    #[test]
    fn a_tech_is_offered_through_its_end_epoch() {
        let mut fixture = Fixture::new();
        let tech = crate::techs::Tech { id: 9962, end_epoch: 1, ..crate::techs::Tech::default() };
        fixture.techs.push(tech);
        let mut world = fixture.world(5);
        world.set_epochs_from_settings(1, 1, 13);
        assert!(world.available(1, &tech), "the end epoch itself still offers it");
        world.set_epochs_from_settings(1, 2, 13);
        assert!(!world.available(1, &tech), "past the end epoch it is obsolete");
    }

    /// Civilization slots 16 and 20 change the player's conversion susceptibility (×) and
    /// elevation bonus (+) once; slots 8 and 18 raise a class's area effect and repair rate
    /// (at least 1) by its base times the value.
    #[test]
    fn civilization_slots_change_players_and_classes() {
        let mut fixture = Fixture::new();
        fixture.classes[1].area_effect = 2.0;
        fixture.classes[1].repair_rate = 5.0;
        fixture.sets =
            std::vec![[0u64; crate::effects::SET_WORDS], [1 << 1; crate::effects::SET_WORDS]];
        let mut world = fixture.world(5);
        let mut category = crate::civilization::Category {
            unit_set: 1,
            ..crate::civilization::Category::default()
        };
        for (slot, value) in [(16, 0.5), (20, 0.25), (8, 0.5), (18, 0.1)] {
            category.values[slot - 1] = value;
        }
        let powers = [16, 20, 8, 18].map(|slot| crate::civilization::Power { category: 0, slot });
        world.apply_civilization(1, powers.into_iter(), &[category]);
        assert_eq!(world.conversion_susceptibility[1], 0.5, "halved");
        assert_eq!(world.elevation_bonus[1], 0.25, "a quarter more on high ground");
        assert_eq!(world.kind(1, 1).area_effect, 3.0, "2 + 2 x 0.5");
        assert_eq!(world.kind(1, 1).repair_rate, 6.0, "5 + at least 1");
        assert_eq!(world.conversion_susceptibility[2], 1.0, "another player's is its own");
    }

    /// Slot 9 shortens food gathering for every class but fishing boats (unit class 22), slot
    /// 17 for fishing boats alone, and slot 19 widens a class's auras.
    #[test]
    fn food_slots_split_on_fishing_boats() {
        let mut fixture = Fixture::new();
        fixture.classes[1].gather_milliseconds[4] = 1000;
        fixture.classes[2].gather_milliseconds[4] = 1000;
        fixture.classes[2].unit_class = 22;
        fixture.sets =
            std::vec![[0u64; crate::effects::SET_WORDS], [0b110; crate::effects::SET_WORDS]];
        let mut world = fixture.world(5);
        let mut category = crate::civilization::Category {
            unit_set: 1,
            ..crate::civilization::Category::default()
        };
        for (slot, value) in [(9, 0.2), (17, 0.5), (19, 0.25)] {
            category.values[slot - 1] = value;
        }
        let powers = [9, 17, 19].map(|slot| crate::civilization::Power { category: 0, slot });
        world.apply_civilization(1, powers.into_iter(), &[category]);
        assert_eq!(world.kind(1, 1).gather_milliseconds[4], 800, "slot 9 on a land gatherer");
        assert_eq!(world.kind(1, 2).gather_milliseconds[4], 500, "slot 17 on a fishing boat");
        // Stat 0x13 adds the class's 1.0 times the value but at least 1.0 (00669ee6).
        assert_eq!(world.kind(1, 1).reach.0, 2.0, "a quarter is raised to a whole step");
    }

    /// The fixture with a tech 9150 whose event carries kind 9 and the later attributes.
    fn powers_fixture() -> Fixture {
        let mut fixture = Fixture::new();
        fixture.classes[1].mana_regeneration = 1;
        fixture.classes[1].flight_milliseconds = 30_000;
        let first = u16::try_from(fixture.event_effects.len()).unwrap();
        let effect = |attribute, add| crate::effects::Effect {
            kind: 2,
            object: 1,
            attribute,
            add,
            area_effect: 7,
            ..Default::default()
        };
        let obsolete =
            crate::effects::Effect { kind: 9, tech_id: 9000, ..crate::effects::Effect::default() };
        fixture.effects.extend([
            obsolete,
            effect(36, 0.0),
            effect(37, 0.0),
            effect(40, 0.0),
            effect(41, 2.0),
            effect(10, 500.0),
            effect(11, 3.0),
        ]);
        for k in 0..7 {
            fixture.event_effects.push(u16::try_from(fixture.effects.len() - 7 + k).unwrap());
        }
        fixture.events.push(crate::effects::Event { first, count: 7 });
        let base = *fixture.techs.iter().find(|t| t.id == 9100).unwrap();
        let event = i32::try_from(fixture.events.len() - 1).unwrap();
        let at = fixture.techs.partition_point(|t| t.id < 9150);
        fixture.techs.insert(at, crate::techs::Tech { id: 9150, research_event: event, ..base });
        fixture
    }

    /// A tech 9150 whose event obsoletes the citizen's training tech (kind 9) and gives the
    /// fighter class (1) the later attributes: 36 and 37 (the conversion flags), 40 (area
    /// effect 7 first), 41 (mana regeneration +2), 10 (flight time +500 ms) and 11 (hero morale
    /// +3). After it, citizens cannot be trained, the other player's fighters are untouched, and
    /// a save carries every new stat into a world that checksums the same.
    #[test]
    fn later_tech_attributes_and_obsolete_effects() {
        let (mut first, mut second) = (powers_fixture(), powers_fixture());
        let mut world = first.world(5);
        let fighters = [1u8, 0].map(|o| world.spawn(o, 1, 6.5, f32::from(o) * 2.0 + 2.5, None));
        for id in fighters {
            let index = world.index_of(id.unwrap()).unwrap();
            world.units[crate::map::index(index)].houses = [4, 0, 0, 0];
        }
        let aloft = world.index_of(fighters[0].unwrap()).unwrap();
        world.units[crate::map::index(aloft)].flight_milliseconds = 10_001;
        let citizen = *crate::techs::find(world.rules.techs, 9000).unwrap();
        assert!(world.available(1, &citizen), "citizens are trained at first");
        let before = world.checksum();
        assert!(world.grant(1, 9150));
        assert_ne!(world.checksum(), before, "the new stats are checksummed");
        assert!(!world.available(1, &citizen), "obsolete by kind 9");
        assert!(world.available(0, &citizen), "for that player alone");
        let fighter = world.kind(1, 1);
        assert!(fighter.converts_priests && fighter.converts_buildings, "both flags");
        assert_eq!(fighter.area_effects[0], 7, "the effect's area effect first");
        let houses = fighters.map(|id| world.unit(id.unwrap()).unwrap().houses[0]);
        assert_eq!(houses, [0, 4], "made again for that player's: no Houses counted yet");
        assert_eq!(fighter.mana_regeneration, 3, "one and two");
        assert_eq!(fighter.flight_milliseconds, 30_500, "half a second longer aloft");
        assert_eq!(fighter.hero_morale, 3.0, "morale added");
        let aloft = world.unit(fighters[0].unwrap()).unwrap().flight_milliseconds;
        assert_eq!(aloft, 10_168, "10 167.68 of 30 500, rounded up");
        let untouched = world.kind(0, 1);
        assert!(!untouched.converts_priests && untouched.mana_regeneration == 1);
        let mut bytes = std::vec![0u8; 1 << 20];
        let length = crate::save::save(&world, &mut bytes).unwrap() as usize;
        let mut loaded = second.world(1);
        crate::save::load(&mut loaded, &bytes[..length]).unwrap();
        assert_eq!(loaded.kind(1, 1), fighter, "every stat kept");
        crate::digest::assert_loaded(&loaded, &mut world);
    }

    /// The tribute tax is 0.4 (`DAT_0082d12c`) until a tech with attribute 38 sets it to its
    /// `multiply` (005ba6d6), for the player who researched it alone.
    #[test]
    fn a_tech_sets_its_players_tribute_tax() {
        let mut fixture = powers_fixture();
        fixture.effects.push(crate::effects::Effect {
            kind: 2,
            attribute: 38,
            multiply: 0.25,
            ..Default::default()
        });
        fixture.event_effects.push(u16::try_from(fixture.effects.len() - 1).unwrap());
        fixture.events.last_mut().unwrap().count = 8;
        let mut world = fixture.world(5);
        assert_eq!(world.tribute_tax(1), 0.4);
        assert!(world.grant(1, 9150));
        assert_eq!((world.tribute_tax(1), world.tribute_tax(0)), (0.25, 0.4));
    }

    /// A class's sight raised while a unit of it, made this tick, still waits for the tick's
    /// end: the player's list (`+0x450`) lacks it, so the loops at 005ba810 and 005ba866 pass it
    /// over, and the unit on the list sees farther. The new one sees nothing yet; added, it lays
    /// the disk of its class as it is by then.
    #[test]
    fn a_unit_made_this_tick_sees_as_its_class_does_when_it_is_added() {
        let mut fixture = Fixture::new();
        fixture.classes[1].line_of_sight = 1.0;
        let mut world = fixture.world(5);
        world.spawn(1, 1, 3.5, 3.5, None).unwrap();
        world.added.ticking = true;
        world.spawn(1, 1, 6.5, 6.5, None).unwrap();
        let old = *world.kind(1, 1);
        world.replace_class(1, 1, old, crate::classes::Class { line_of_sight: 2.0, ..old });
        assert_eq!(world.map().visibility(1, 3, 5), 2, "the listed unit sees two tiles away");
        assert_eq!(world.map().visibility(1, 6, 6), 0, "the new one not even its own tile");
        world.add_pending_units();
        world.added.ticking = false;
        assert_eq!(world.map().visibility(1, 6, 4), 2, "two tiles away once added");
        // A move to another tile takes its disk along.
        let index = world.unit_count - 1;
        world.relocate(index, 7.25, 6.25);
        assert_eq!(world.map().visibility(1, 9, 6), 2, "two tiles away from the new tile");
    }

    /// A unit a tech converted is not on its player's list until the tick's end, so another
    /// conversion of the same tick, from the class the first gave, finds nobody (006363cd): the
    /// unit stays of that class, and only a later tick's conversion takes it on.
    #[test]
    fn a_second_conversion_of_the_tick_passes_over_the_first_ones() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(5);
        world.spawn(1, 1, 3.5, 3.5, None).unwrap();
        world.added.ticking = true;
        world.convert_units(1, 1, 2);
        let first = world.units()[0].id;
        world.convert_units(1, 2, 3);
        assert_eq!((world.units()[0].class, world.units()[0].id), (2, first), "passed over");
        world.add_pending_units();
        world.convert_units(1, 2, 3);
        assert_eq!(world.units()[0].class, 3, "on the list now");
        assert_ne!(world.units()[0].id, first, "made anew again");
    }

    /// A research tech is queued at one building only: a second building's order for it is
    /// ignored and costs nothing, until the first is cancelled and refunded. An epoch goes in
    /// front of the waiting items, behind the one in production.
    #[test]
    fn research_queues_once_and_epochs_go_first() {
        let mut fixture = Fixture::new();
        let epoch = crate::techs::Tech {
            id: 1,
            epoch: 1,
            build_milliseconds: 1000,
            producers: [4, 0, 0, 0],
            producer_count: 1,
            ..crate::techs::Tech::default()
        };
        fixture.techs.insert(0, epoch);
        let mut world = fixture.world(5);
        world.set_stockpile(1, [0, 0, 500, 500, 500, 500, 500]);
        let first = world.spawn(1, 4, 3.5, 3.5, None).unwrap();
        let second = world.spawn(1, 4, 8.5, 8.5, None).unwrap();
        let index = |world: &crate::world::World<'_>, id| world.index_of(id).unwrap();
        world.order_research(1, first, 9100);
        let paid = world.player(1).unwrap().stockpile;
        world.order_research(1, second, 9100);
        assert_eq!(world.unit(second).unwrap().queue_length, 0, "queued elsewhere already");
        assert_eq!(world.player(1).unwrap().stockpile, paid, "and nothing paid");
        world.order_dequeue(1, first, 9100);
        world.order_research(1, second, 9100);
        assert_eq!(world.unit(second).unwrap().queue_length, 1, "free again once refunded");
        // The second building trains a citizen, starts it, then queues another and the epoch.
        world.order_train(1, second, 2);
        world.units[crate::map::index(index(&world, second))].production_milliseconds = 500;
        world.order_research(1, second, 1);
        let queue = world.queue(world.unit(second).unwrap()).to_vec();
        let position = |id| {
            u16::try_from(
                world.rules.techs.iter().position(|t: &crate::techs::Tech| t.id == id).unwrap(),
            )
            .unwrap()
        };
        assert_eq!(queue[0], Item::Research(position(9100)), "the item in production stays");
        assert_eq!(queue[1], Item::Research(position(1)), "the epoch next");
        assert_eq!(queue[2], Item::Unit(2), "the citizen waits behind it");
    }

    /// A queue takes far more than five items, as the original's vector does (`FUN_005e8908`
    /// never refuses for room): forty citizens, then a research tech behind them, then the
    /// epoch, which goes behind the citizen in production. Filled to the port's bound, it
    /// refuses one more and takes nothing for it. Two runs end alike.
    #[test]
    fn a_queue_takes_far_past_five() {
        let mut checksums = std::vec::Vec::new();
        for _ in 0..2 {
            let mut fixture = Fixture::new();
            fixture.techs.insert(
                0,
                crate::techs::Tech {
                    id: 1,
                    epoch: 1,
                    build_milliseconds: 1000,
                    producers: [4, 0, 0, 0],
                    producer_count: 1,
                    ..crate::techs::Tech::default()
                },
            );
            let mut world = fixture.world(5);
            world.set_stockpile(1, [0, 0, 1 << 24, 1 << 24, 1 << 24, 1 << 24, 1 << 24]);
            let center = world.spawn(1, 4, 3.5, 3.5, None).unwrap();
            for _ in 0..40 {
                world.order_train(1, center, 2);
            }
            let length = |world: &crate::world::World<'_>| world.unit(center).unwrap().queue_length;
            assert_eq!(length(&world), 40, "forty, where the port once stopped at five");
            world.order_research(1, center, 9100);
            assert_eq!(length(&world), 41, "a research tech behind them");
            world.units[crate::map::index(world.index_of(center).unwrap())]
                .production_milliseconds = 500;
            world.order_research(1, center, 1);
            assert_eq!(length(&world), 42, "and the epoch");
            let epoch = world.rules.techs.iter().position(|t| t.id == 1).unwrap();
            let queue = world.queue(world.unit(center).unwrap());
            assert_eq!(queue[1], Item::Research(u16::try_from(epoch).unwrap()), "next up");
            assert_eq!(queue[0], Item::Unit(2), "behind the citizen in production");
            let research = world.rules.techs.iter().position(|t| t.id == 9100).unwrap();
            let research = Item::Research(u16::try_from(research).unwrap());
            assert_eq!(queue[41], research, "the research tech last");
            checksums.push(world.checksum());
        }
        assert_eq!(checksums[0], checksums[1], "the same game twice");
    }

    /// A multiplied stat truncates the unrounded `base × factor` as `_ftol` does: 10 × 0.7f
    /// is 6.99999988, so 6 (an `f32` product rounds it to 7 first); with the nudge, or for
    /// 20 × 0.5, both give the whole number.
    #[test]
    #[allow(clippy::cast_possible_truncation, reason = "the old rule, for comparison")]
    fn multiplied_stats_truncate_the_unrounded_product() {
        let effect = crate::effects::Effect { multiply: 0.7, ..Default::default() };
        assert_eq!(super::int_change(100, 10, &effect, false), 106, "6 added");
        assert_eq!((10.0f32 * 0.7) as i64, 7, "the float product rounds up first");
        assert_eq!(super::int_change(100, 10, &effect, true), 107, "the nudge lifts it");
        let half = crate::effects::Effect { multiply: 0.5, ..Default::default() };
        assert_eq!(super::int_change(0, 20, &half, false), 10, "agreeing");
    }
}
