//! Priests converting enemy units (`EEUCBasicPriest`, `FUN_005fff1b`; `notes/combat.md` 4.2).
//!
//! A priest's attack on an eligible target is a conversion attempt. The target must be an
//! enemy of a player the priest's player is at war with, alive, on the map and not frozen,
//! with a class whose resistance is below one (the whole test is `World::convertible`,
//! `EEUCBasicPriest::virtual_55`). Once the priest's start delay has passed since
//! its attempts on the target began, and with mana for the cost (`dbworld` row 46, 50 in the
//! user's install, capped at the priest's maximum), each attempt makes one draw from the
//! synchronized generator and converts when the draw is at most `(1 − resistance) × chance`.
//! Conversion builds the target's class anew for the priest's player where it stands, with
//! its hit points and facing, removes the old unit without a body, takes the cost from the
//! priest's mana and restarts its delay.
//!
//! A priest's mana (`EEUCBasicPriest::UpdateUnit` 00600664) regenerates on its own countdown,
//! which `EEComplexUnit::Reset` starts at the class's regeneration: each update takes the
//! tick's milliseconds off it, and once below 1 the mana grows by the regeneration, up to the
//! maximum, and the countdown restarts at 5000. Only the priests' classes (unit classes 13, 14
//! and 26, whose update is 00600664) do this; a hero carries a regeneration but its land update
//! never reads it. A trained unit starts with no mana.
//!
//! Simplifications, each marked: on the legacy (unscripted) path attempts come with the
//! priest's attack cadence, not the 1000 ms accumulator; the draw is `URandom::Generate` on the
//! synchronized generator. Units near the target convert with it when a wonder's power lets
//! them (`game::wonders`).

use crate::units::Unit;
use crate::world::World;

/// How often mana regenerates, in game milliseconds.
pub const MANA_MILLISECONDS: u32 = 5000;
/// The cybers (dbunitset 56, "Cybers"; class `+0x622`, `UnitSetContains_004a7618(…, 0x38)`): a
/// cyber priest, or a cyber target, is not stopped by a conversion immunity.
pub const CYBER_SET: i32 = 56;
/// The scenario flares (dbunitset 138): their class's slot 26 (00605664, class `+0x626`)
/// answers that they may not be targeted.
pub const FLARE_SET: i32 = 138;
/// What a conversion costs in mana (`dbworld` row 46 in the user's install).
const COST: u32 = 50;
const _: () = assert!(MANA_MILLISECONDS % crate::time::TICK_MILLISECONDS == 0, "whole ticks");
const _: () = assert!(COST > 0);
/// The margin a loaded ratio's mana is rounded with (`_DAT_00825f50`, the `f32` nearest 1e-5).
const MARGIN: f32 = 1e-5;
/// The unit classes whose update is the priests' (`EEUCBasicPriest::UpdateUnit` 00600664, through
/// 00604e69): the land priest, the naval priest and the helicopter priest.
pub const PRIEST_KINDS: [i32; 3] = [13, 14, 26];

/// Whether units of `class` keep a mana clock: a priest's class with a regeneration (class
/// `+0x57c` above 0).
pub fn regenerates_mana(class: &crate::classes::Class) -> bool {
    let regenerates = PRIEST_KINDS.contains(&class.unit_class) && class.mana_regeneration > 0;
    assert!(!regenerates || class.unit_class >= 13, "only the priests' classes");
    regenerates
}

/// A saved ratio of `maximum` back as a whole value, as `EEComplexUnit::ConvertLoadedRatios`
/// (005e5e7a) turns each of the four (`+0x29c`, the flight time `+0x28c`, `+0x284`, the mana
/// `+0x2d0`): `maximum * ratio + 1e-5` on the x87, floored (`FUN_0053ba92`), and 1 when that
/// leaves nothing of a ratio that was not 0.
pub(crate) fn loaded_ratio(maximum: u32, ratio: f32) -> u32 {
    use crate::scalar::X87;
    let value = X87::load_double(f64::from(maximum)) * X87::load(ratio) + X87::load(MARGIN);
    let rounded = value.round();
    let floored = if value < X87::load_double(f64::from(rounded)) { rounded - 1 } else { rounded };
    let mut whole = u32::try_from(floored).unwrap_or(0);
    if ratio != 0.0 && whole == 0 {
        whole = 1;
    }
    assert!(ratio == 0.0 || whole >= 1, "a recorded ratio leaves something");
    assert!(ratio > 1.0 || !ratio.is_finite() || whole <= maximum.max(1), "within the ratio");
    whole
}

/// A saved unit's hit points from its ratio, as `EEUnit::ConvertLoadedRatios` (00616e4d, run on
/// every unit by `NotifyPlayersLoaded_00531079`) turns it back: `maximum * ratio + 1e-5` on the
/// x87, stored as a float, then rounded to nearest (not floored, as [`loaded_ratio`]'s four
/// are), and 1 when that leaves nothing of a ratio that was not 0.
pub fn loaded_hit_points(maximum: u32, ratio: f32) -> u32 {
    use crate::scalar::X87;
    let value = X87::load_double(f64::from(maximum)) * X87::load(ratio) + X87::load(MARGIN);
    let rounded = u32::try_from(crate::scalar::round_ties_even(value.store())).unwrap_or(0);
    let whole = if ratio != 0.0 { rounded.max(1) } else { rounded };
    assert!(ratio == 0.0 || whole >= 1, "a recorded ratio leaves something");
    assert!(ratio > 1.0 || !ratio.is_finite() || whole <= maximum.max(1), "within the ratio");
    whole
}

/// [`loaded_hit_points`] of any ratio, as the signed word: a building may have been saved at 0
/// or below ([`Unit::spent`]). There too a ratio that is not 0 and rounds to 0 gives 1.
pub(crate) fn loaded_health(maximum: u32, ratio: f32) -> i64 {
    use crate::scalar::X87;
    assert!(ratio.is_finite(), "a number");
    if ratio > 0.0 {
        return i64::from(loaded_hit_points(maximum, ratio));
    }
    let value = X87::load_double(f64::from(maximum)) * X87::load(ratio) + X87::load(MARGIN);
    let rounded = crate::scalar::round_ties_even(value.store());
    let health = if ratio != 0.0 && rounded == 0 { 1 } else { i64::from(rounded) };
    assert!(health <= 1, "none, or below, or the one");
    health
}

/// The ratio a unit of a replaced seat is converted from: its file's `ratio` saved once more
/// before anything converted it. `ReplaceComputerPlayerWithHuman_0052da13` (from `CreatePlayers`)
/// saves the computer player and loads the copy, while the conversion (`NotifyPlayersLoaded`
/// 00531079) runs at the set-up's very end, so `EEUnit::Save` (00616eec) and
/// `EEComplexUnit::Save` (005e71d4, 005e725c, 005e75cb, 005e7964) read the ratio's own bits as a
/// whole number and divide them by `maximum`, on the x87, stored: 1.0, 0x3f800000, over 1000
/// becomes 1065353.25. A ratio below 0 has the bits of a negative number, about as far below.
fn resaved_ratio(maximum: u32, ratio: f32) -> f32 {
    use crate::scalar::X87;
    let word = i32::from_ne_bytes(ratio.to_bits().to_ne_bytes());
    if word == 0 || maximum == 0 {
        return 0.0;
    }
    let saved = (X87::load_double(f64::from(word)) / X87::load_double(f64::from(maximum))).store();
    assert!(saved.is_finite(), "a whole number's share");
    assert!((saved > 0.0) == (word > 0), "on its ratio's side of 0");
    saved
}

/// The least count [`resaved_ratio`] leaves of a class's room or maximum: the bits of the ratio,
/// here of 1 in two million, less than one of any class's.
const RESAVED_LEAST: u32 = 0x3500_0000;

/// Whether a unit can hold `count` of `maximum`, its class's room for a garrison: no more than
/// that, or what a load leaves in a seat a person took from a computer player ([`resaved_ratio`]),
/// about a thousand million, which the original compares and saves as any other count.
pub(crate) fn holds(maximum: u32, count: u32) -> bool {
    let resaved = count >= RESAVED_LEAST;
    let holds = count <= maximum || resaved;
    assert!(holds || count > maximum, "within the room is always held");
    assert!(!resaved || holds, "a seat's count is held");
    holds
}

/// A record's `ratio` of `maximum` as a count, `None` for one no save writes: not a number, below
/// 0, or above 1 without being what is left of a count [`holds`] allows.
pub(crate) fn recorded_count(maximum: u32, ratio: f32) -> Option<u32> {
    if !ratio.is_finite() || ratio < 0.0 {
        return None;
    }
    let count = loaded_ratio(maximum, ratio);
    let counted = ratio <= 1.0 || holds(maximum, count);
    assert!(counted || ratio > 1.0, "a share is always a count");
    assert!(!counted || count <= maximum.max(1) || count >= RESAVED_LEAST, "one or the other");
    counted.then_some(count)
}

/// A record's `ratio` of the hit points last seen (`+0x29c`), `None` for no number or one below 0.
/// It may well be above 1, and the original counts it like any other (005e5e7a): the editor never
/// updates a unit, so one placed with more hit points than its class has by the save keeps them
/// here. Such a unit takes itself for hit at its first update (TakingLightDamage 5000). In The
/// Peloponnesian War a computer player's men of 65 hit points were last seen at 111, so they flee,
/// find nothing to flee from and go idle again, behind the women in the list its farms are given
/// out by.
pub(crate) fn recorded_seen(maximum: u32, ratio: f32) -> Option<u32> {
    if !ratio.is_finite() || ratio < 0.0 {
        return None;
    }
    let seen = loaded_ratio(maximum, ratio);
    assert!(ratio == 0.0 || seen >= 1 || ratio > 1.0, "a share leaves something");
    assert!(ratio > 1.0 || seen <= maximum.max(1), "a share is within the maximum");
    Some(seen)
}

impl World<'_> {
    /// A priest's mana countdown for one update (`EEUCBasicPriest::UpdateUnit` 00600664, after
    /// the hit points' regeneration): the tick's milliseconds come off it, and once it is below 1
    /// the mana grows by the class's regeneration, never above the maximum (a unit raised above
    /// it falls back to it), and the countdown restarts at 5000. Other classes keep no mana
    /// clock, and a cinematic (`DAT_00918ea0`) stops it.
    pub(crate) fn mana_turn(&mut self, index: u32) {
        // Most units have no mana: they leave before the unit is copied.
        if self.cinematic || !regenerates_mana(self.class_of(&self.units[crate::map::index(index)]))
        {
            return;
        }
        let unit = self.units[crate::map::index(index)];
        let class = self.class_of(&unit);
        let (maximum, rate) = (class.mana_maximum, class.mana_regeneration);
        // The tick's whole milliseconds (`EEPhysics+0xa4`), as the units' integer timers count.
        let tick = self.step_milliseconds_signed();
        let mut countdown = unit.mana_milliseconds.saturating_sub(tick);
        if countdown < 1 {
            self.units[crate::map::index(index)].mana = unit.mana.saturating_add(rate).min(maximum);
            countdown = i32::try_from(MANA_MILLISECONDS).expect("5000");
        }
        self.units[crate::map::index(index)].mana_milliseconds = countdown;
        assert!(countdown >= 1, "a countdown that ran out restarts");
        assert!(self.units[crate::map::index(index)].mana <= maximum.max(unit.mana));
    }

    /// Unit `id`'s mana as a scenario or saved game recorded it: a ratio of the maximum, which
    /// `EEComplexUnit::ConvertLoadedRatios` (005e5e7a, read from the disassembly) turns back
    /// on the x87 stack as `floor(maximum × ratio + 1e-5)` (`_DAT_00825f50`, then
    /// `FUN_0053ba92`), raised to 1 when that is 0 but the ratio was not; and the countdown
    /// to its next regeneration (`+0x2cc`), kept as the file has it for the classes whose
    /// update reads it. Returns whether `id` names a unit.
    pub fn restore_mana(&mut self, id: u32, ratio: f32, countdown: i32) -> bool {
        let Some(index) = self.index_of(id) else { return false };
        let unit = self.units[crate::map::index(index)];
        let class = self.class_of(&unit);
        let (maximum, regenerates) = (class.mana_maximum, regenerates_mana(class));
        let mana = loaded_ratio(maximum, ratio);
        let unit = &mut self.units[crate::map::index(index)];
        unit.mana = mana;
        if regenerates {
            unit.mana_milliseconds = countdown;
        }
        assert!(ratio > 1.0 || !ratio.is_finite() || mana <= maximum.max(1), "within the ratio");
        assert!(ratio == 0.0 || mana >= 1, "a recorded ratio leaves some mana");
        true
    }

    /// Turns the ratios the units of `chunk` were saved with into whole values by the classes as
    /// they now stand: hit points, the hit points last seen, flight time, garrison count and
    /// mana (`EEUnit` slot 27, `ConvertLoadedRatios` 00616e4d and 005e5e7a). The original runs it
    /// near the end of a file's set-up (`EEWorld::NotifyPlayersLoaded` 00531079, called by
    /// `SetUpGame` 0052e7c8 alone, for a loaded file). After it come only each player's towns
    /// started again (`RestartTowns` 00559117) and then its stranded units killed
    /// (`KillStrandedUnits` 00557585): neither changes a maximum or reads a ratio, and the kill
    /// asks only whether the hit points are 0, which no maximum makes of a ratio that is not. It
    /// runs once the techs, the wonders, the variant and the civilizations
    /// have made the maxima what they were at the save; nothing rescales a unit before that,
    /// with the loading flag `DAT_00918e98` up. So whoever sets the civilizations after
    /// [`crate::original::load`] calls this after them. A unit of a seat a person took from a
    /// file's computer player is left with the hit points of `resaved_ratio`: about 1,065
    /// million, in the original too. Returns how many units it converted.
    pub fn convert_loaded_ratios(&mut self, chunk: &[u8]) -> Result<u32, scenario::Error> {
        use scenario::players_fields::ComplexUnit;
        let mut converted = 0u32;
        let mut convert = |saved: scenario::players::Unit| {
            let Some(index) = self.index_of(saved.unit_id) else { return };
            let unit = self.units[crate::map::index(index)];
            let ratio = saved.hit_points;
            // The dead stay dead, and a ratio that is no number leaves the unit as placed. One
            // standing at 0 or below is converted by the final maximum as any other.
            let placed = if ratio <= 0.0 { unit.spent() } else { unit.hit_points > 0 };
            if !unit.alive || !placed || !ratio.is_finite() {
                return;
            }
            let class = self.class_of(&unit);
            let (maximum, mana_maximum) = (class.hit_points, class.mana_maximum);
            let again = self.replaced_seats() >> unit.owner & 1 != 0;
            let ratio = if again { resaved_ratio(maximum, ratio) } else { ratio };
            let health = loaded_health(maximum, ratio);
            self.units[crate::map::index(index)].set_health(health);
            if let Some((ratio, countdown)) = saved.mana {
                let ratio = if again { resaved_ratio(mana_maximum, ratio) } else { ratio };
                self.restore_mana(saved.unit_id, ratio, countdown);
            }
            converted += 1;
        };
        scenario::players::read(chunk, &mut |_| {}, &mut convert)?;
        let usable = |ratio: f32| ratio.is_finite() && ratio >= 0.0;
        let read = scenario::players_fields::read(chunk)?;
        for player in read.players.iter() {
            for bucket in player.player.roster.buckets.iter() {
                for record in bucket.iter() {
                    let Some(saved) = record.complex_unit else { continue };
                    let Some(index) = self.index_of(record.rts.unit_id) else { continue };
                    let class = *self.class_of(&self.units[crate::map::index(index)]);
                    let seats = self.replaced_seats();
                    let unit = &mut self.units[crate::map::index(index)];
                    if !unit.alive {
                        continue;
                    }
                    let again = seats >> unit.owner & 1 != 0;
                    let resaved = |maximum: u32, ratio: f32| {
                        if again && usable(ratio) { resaved_ratio(maximum, ratio) } else { ratio }
                    };
                    let seen = f32::from_bits(saved.words_210[ComplexUnit::SEEN_AT]);
                    let seen = resaved(class.hit_points, seen);
                    if let Some(seen) = recorded_seen(class.hit_points, seen) {
                        unit.seen_hit_points = seen;
                    }
                    let flight = f32::from_bits(saved.words_210[ComplexUnit::FLIGHT_AT]);
                    let flight = resaved(class.flight_milliseconds, flight);
                    if class.flight_milliseconds > 0 && usable(flight) {
                        unit.flight_milliseconds = loaded_ratio(class.flight_milliseconds, flight);
                    }
                    let garrison = resaved(class.garrison_capacity, saved.attacker.float);
                    if let Some(count) = recorded_count(class.garrison_capacity, garrison) {
                        unit.garrison = count;
                    }
                }
            }
        }
        assert!(converted <= self.unit_count, "a unit once each");
        assert!(self.units().iter().all(|u| self.sound(u)), "the living live");
        Ok(converted)
    }

    /// What a conversion costs priest `priest`: `dbworld` row 46, capped at its maximum mana
    /// (`ConversionManaCost_005ffeea`).
    pub fn conversion_cost(&self, priest: &Unit) -> u32 {
        let maximum = self.class_of(priest).mana_maximum;
        let cost = COST.min(maximum);
        assert!(cost <= COST, "never above the table's cost");
        assert!(cost <= maximum, "never above what the priest can hold");
        cost
    }

    /// Priest `index` tries to convert unit `target_index`; returns whether it converted.
    pub(crate) fn attempt_conversion(&mut self, index: u32, target_index: u32) -> bool {
        let (priest, target) =
            (self.units[crate::map::index(index)], self.units[crate::map::index(target_index)]);
        if !self.convertible(&priest, &target) {
            return false;
        }
        // The game clock as the tick reads it (milliseconds); 0 is kept for "none", before any
        // tick has run.
        let now = self.now_milliseconds().max(self.step_milliseconds().max(1));
        let start = if priest.conversion_start == 0 { now } else { priest.conversion_start };
        self.units[crate::map::index(index)].conversion_start = start;
        let waited = now - start;
        let cost = self.conversion_cost(&priest);
        if waited < self.class_of(&priest).conversion_delay_milliseconds
            || priest.mana < cost
            || cost == 0
        {
            return false;
        }
        let converts = self.draw_conversion(index, target_index).is_some();
        assert!(self.units[crate::map::index(index)].mana <= priest.mana, "mana only spent");
        assert!(!converts || self.units[crate::map::index(target_index)].corpse == 0, "no body");
        converts
    }

    /// The draw of a conversion attempt: one draw from the synchronized generator, and the
    /// target converts when it is at most `(1 − resistance) × susceptibility × chance`; a target
    /// frozen or shielded is not converted, the draw spent all the same. On success the priest
    /// pays the cost and its clock stops; returns the converted unit's new id.
    pub(crate) fn draw_conversion(&mut self, index: u32, target_index: u32) -> Option<u32> {
        let (priest, target) =
            (self.units[crate::map::index(index)], self.units[crate::map::index(target_index)]);
        let (chance, target_class) =
            (self.class_of(&priest).conversion_chance, *self.class_of(&target));
        let u = self.random_quotient();
        // The target owner's susceptibility (`player+0xa34`, civilization slot 16).
        let susceptibility = self.conversion_susceptibility[usize::from(target.owner)];
        assert!(susceptibility >= 0.0, "a susceptibility never inverts the chance");
        // Only the frozen flag (`+0x33b`) is tested after the draw: a conversion immunity
        // received meanwhile does not save the target here (`FUN_005fff1b`).
        let guarded = target.frozen || !target.alive;
        // The bound is formed on the stack and compared with the unstored draw (`fcompp`,
        // 00600039..0060004a).
        let bound = (crate::scalar::X87::load(1.0) - target_class.conversion_resistance)
            * susceptibility
            * chance;
        let converts = !guarded && u <= bound;
        let mut converted = None;
        if converts {
            converted = self.convert(target_index, priest.owner);
            // A wonder's power spreads it to the units around (`ConvertTarget` 006000c6), before
            // the cost is paid.
            if let Some(id) = converted {
                self.spread_conversion(index, id);
            }
            let cost = self.conversion_cost(&priest);
            let priest = &mut self.units[crate::map::index(index)];
            priest.mana = priest.mana.saturating_sub(cost);
            priest.conversion_start = 0;
        }
        assert!((0.0..1.0).contains(&u.double()), "a fraction");
        assert!(converted.is_none() || converts, "only a conversion makes a unit");
        converted
    }

    /// Unit `index` passes to player `owner`: its class is built anew for the owner where it
    /// stands, with its hit points and facing, and the old unit leaves without a body; returns
    /// the new unit's id, if there was room for it.
    pub(crate) fn convert(&mut self, index: u32, owner: u8) -> Option<u32> {
        let mut old = self.units[crate::map::index(index)];
        assert!(old.alive && old.owner != owner, "a living unit changes hands");
        // One a change of owner left with no hit points ([`Unit::spent`]) never changes hands
        // again **[sure]**. `ChangeUnitOwner_00638670` has five callers and each asks: the
        // priest's target and those a wonder's power reaches must have more than 0 (006000c6,
        // twice, through slot 55), as must the units a trigger gives away in both its walks
        // (005acc11); and 00638b72 gives away a carrier's passengers, among which none has 0
        // (`LoadOccupant` 005e8715 refuses one).
        assert!(old.hit_points > 0, "only one with hit points changes hands");
        // The class factory builds it (`ReplaceUnitForNewOwner_0062f2e5` → `CreateUnitAtTile`
        // 0061ed60), so a complex unit draws its bob phase (`crate::factory`).
        let at = (old.x, old.y);
        let made =
            self.spawn_counted(owner, old.class, at, Some(old.hit_points), (true, true)).ok();
        if let Some(id) = made {
            let new = self.index_of(id).expect("just made");
            // A carrier made on the old one's tile moved it (00606c31, `crate::eviction`), and
            // copies the place it was moved to with the rest of its transformation (005e980b).
            old = self.units[crate::map::index(index)];
            if (old.x, old.y) != at {
                self.stands_apart(new, (old.x, old.y));
            }
            // Its slot 2 copies the old unit, passengers included (`crate::transfer`).
            self.copy_from(new, &old);
            self.copy_old_unit(new, &old);
            self.units[crate::map::index(new)].builders_kept = self.builders_carried(index);
            // Then what any unit takes of it (`crate::unit_copy`).
            self.copy_unit(new, &old, old.owner);
            self.passengers_handed(&old, new);
            // The new unit, finished when the old one was, is gained (`SetConstructionFinished(0,
            // 0, 1)` then `(1, 0, 1)`): a building moves the units off its footprint
            // (`crate::eviction`).
            if !old.foundation {
                self.gain_finished(id);
            }
            self.count_converted(&old, owner);
            // The pair goes to the tick's end (`EEPhysics::QueueUnitSwap` 0054770c, from
            // `ChangeUnitOwner_00638670`), which repoints cast goals and contagions
            // (`crate::unit_swaps`).
            self.queue_unit_swap(old.id, id);
            // The clones of its goals end with the queue emptied (`crate::crowding`).
            self.cloned_goals_end(index, (owner, made));
            self.starts_for_new_owner(new, &old);
            assert_eq!(id >> 24, u32::from(owner), "the priest's player's");
            assert!(self.unit(id).is_some_and(|u| u.alive), "alive");
        }
        // `RemoveUnitFromSelection_00559e80`, first in 00638670 (`crate::formation_objects`).
        self.moves.formations.forget_saved(usize::from(self.units[crate::map::index(index)].owner));
        let unit = &mut self.units[crate::map::index(index)];
        unit.hit_points = 0;
        self.kill_as(index, crate::units::Killed::Converted);
        assert!(!self.units[crate::map::index(index)].alive, "the old unit is gone");
        made
    }
}

/// A value of `old` against its maximum `before`, as the same share of `after`
/// (`EEComplexUnit::CopyFrom` 005e979b): the quotient stored, times the new maximum stored, then
/// `fistp`. A class with no maximum keeps none **[port: the original's share of nothing is the
/// integer indefinite, which nothing of such a class reads]**.
pub(crate) fn carried_share(old: u32, before: u32, after: u32) -> u32 {
    if before == 0 {
        return 0;
    }
    let share = crate::ammunition::carried_reload(i32::try_from(old).unwrap_or(0), before, after);
    let carried = u32::try_from(share).unwrap_or(0);
    assert!(old != 0 || carried == 0, "nothing stays nothing");
    assert!(old > before || carried <= after.max(1), "no more than full");
    carried
}

impl World<'_> {
    /// The copy of unit `old` into `new`, just made of its class for another owner (slot 2,
    /// `EEComplexUnit::CopyFrom` 005e979b), as far as its counters go: the old animation from its
    /// first frame (its frame times start again), the rounds, kills, wonder clock, timers and
    /// flags as they are, and the attack timer, the mana and the flight time as their shares of
    /// the new owner's. The rest is [`World::copy_old_unit`]'s.
    fn copy_from(&mut self, new: u32, old: &Unit) {
        self.start_animation(new, old.animation, false);
        let owner = self.units[crate::map::index(new)].owner;
        let unit = &mut self.units[crate::map::index(new)];
        (unit.reload_milliseconds, unit.ammunition) = (old.reload_milliseconds, old.ammunition);
        (unit.kills, unit.wonder_since) = (old.kills, old.wonder_since);
        unit.regeneration_milliseconds = old.regeneration_milliseconds;
        unit.mana_milliseconds = old.mana_milliseconds;
        (unit.heal_search, unit.scan_milliseconds) = (old.heal_search, old.scan_milliseconds);
        (unit.undeletable, unit.locked) = (old.undeletable, old.locked);
        unit.computer_hold = old.computer_hold;
        // The contagions' marks with them: the plague that held the old unit lets that one go
        // when it finds it dead, and nothing then clears the copy's (`World::afflictions`).
        unit.afflictions = old.afflictions;
        self.carry_shares(new, old, (owner, old.class));
        self.carry_reload(new, (old.owner, old.class), (owner, old.class));
        let copied = &self.units[crate::map::index(new)];
        assert!(copied.alive && copied.id != old.id, "the new unit");
        assert!(copied.class == old.class, "of the old one's class");
    }
}

#[cfg(test)]
mod tests {
    /// A share carried to another maximum rounds to the nearest, and a class with none keeps
    /// none.
    #[test]
    fn a_share_is_carried_to_the_new_maximum() {
        assert_eq!(super::carried_share(50, 100, 100), 50);
        assert_eq!(super::carried_share(25, 100, 150), 38, "37.5, to even");
        assert_eq!(super::carried_share(7, 0, 100), 0);
    }

    use crate::world::tests::Fixture;

    /// A certain converter (chance 1, no delay, 100 mana) turns an enemy citizen with no
    /// resistance into its own player's: the citizen is built anew for the priest's player
    /// with its hit points, the old unit leaves no body, and the priest pays 50 mana. A target
    /// whose class resists fully (1) is not converted, and no draw is made.
    #[test]
    fn priests_convert_enemies() {
        for resistance in [0.0f32, 1.0] {
            let mut fixture = Fixture::new();
            fixture.players = 3;
            fixture.classes[1].conversion_chance = 1.0;
            fixture.classes[1].unit_class = 13;
            fixture.classes[1].mana_maximum = 100;
            fixture.classes[2].conversion_resistance = resistance;
            let mut world = fixture.world(5);
            world.set_war(1, 2, true);
            let priest = world.spawn(1, 1, 5.5, 5.5, None).unwrap();
            let target = world.spawn(2, 2, 6.5, 5.5, Some(30)).unwrap();
            let (p, t) = (world.index_of(priest).unwrap(), world.index_of(target).unwrap());
            world.unit_mut(t).kept_yaw = Some(0.25);
            assert_eq!(world.unit(priest).unwrap().mana, 100, "a priest starts with full mana");
            let converted = world.attempt_conversion(p, t);
            assert_eq!(converted, resistance < 1.0);
            let old = world.units()[crate::map::index(t)];
            if converted {
                assert!(!old.alive && old.corpse == 0, "the old unit leaves no body");
                let new = world.units().iter().find(|u| u.alive && u.class == 2 && u.owner == 1);
                assert_eq!(new.map(|u| u.hit_points), Some(30), "its hit points kept");
                assert_eq!(new.and_then(|u| u.kept_yaw), Some(0.25), "and the yaw kept apart");
                assert_eq!(world.unit(priest).unwrap().mana, 50, "the cost paid");
            } else {
                assert!(old.alive && old.owner == 2, "immune");
                assert_eq!(world.unit(priest).unwrap().mana, 100, "nothing paid");
            }
        }
    }

    /// A land priest (unit class 13) may not convert another priest or a building (a town
    /// center made unit class 2) until its class's flags say so (tech attributes 36 and 37);
    /// with them both convert, by the same certain draw.
    #[test]
    fn priests_and_buildings_need_their_techs() {
        let mut fixture = Fixture::new();
        fixture.players = 3;
        fixture.classes[1].conversion_chance = 1.0;
        fixture.classes[1].unit_class = 13;
        fixture.classes[1].mana_maximum = 100;
        fixture.classes[4].unit_class = 2;
        let mut world = fixture.world(5);
        world.set_war(1, 2, true);
        let priest = world.spawn(1, 1, 5.5, 5.5, None).unwrap();
        let other = world.spawn(2, 1, 6.5, 5.5, None).unwrap();
        let hall = world.spawn(2, 4, 5.5, 8.5, None).unwrap();
        let index = |world: &crate::world::World<'_>, id| world.index_of(id).unwrap();
        let (p, o, h) = (index(&world, priest), index(&world, other), index(&world, hall));
        assert!(!world.attempt_conversion(p, o), "not another priest");
        assert!(!world.attempt_conversion(p, h), "nor a building");
        assert_eq!(world.unit(priest).unwrap().mana, 100, "nothing paid");
        let stats = world.stats_mut(1, 1);
        (stats.converts_priests, stats.converts_buildings) = (true, true);
        assert!(world.attempt_conversion(p, o), "a priest, with the first tech");
        world.unit_mut(p).mana = 100;
        assert!(world.attempt_conversion(p, h), "a building, with the second");
        assert!(!world.unit(other).unwrap().alive && !world.unit(hall).unwrap().alive);
    }

    /// The eligibility reads the sets and the family table as `EEUCBasicPriest::virtual_55`
    /// (00600381) does: a target shielded from conversion is still eligible when the priest or
    /// the target is a cyber (unit set 56); a scenario flare (set 138) never is; nor is a target
    /// whose family the priest's ammunition does not act on (here an ammunition outside the
    /// table, whose entry reads 0); nor one the priest lacks the mana for. A plain target
    /// shielded is protected: the immunity alone stops the priest (the out byte).
    #[test]
    fn eligibility_reads_the_sets_and_the_family_table() {
        let mut fixture = Fixture::new();
        fixture.players = 3;
        fixture.classes[1].conversion_chance = 1.0;
        fixture.classes[1].mana_maximum = 100;
        fixture.classes[1].unit_class = 13;
        extern crate std;
        let mut sets = std::vec![[0u64; crate::effects::SET_WORDS]; 139];
        sets[usize::try_from(super::CYBER_SET).unwrap()][0] = 1 << 2;
        sets[usize::try_from(super::FLARE_SET).unwrap()][0] = 1 << 4;
        fixture.sets = sets;
        let mut world = fixture.world(5);
        world.set_war(1, 2, true);
        let priest = world.spawn(1, 1, 5.5, 5.5, None).unwrap();
        let cyber = world.spawn(2, 2, 6.5, 5.5, None).unwrap();
        let flare = world.spawn(2, 4, 5.5, 8.5, None).unwrap();
        let p = *world.unit(priest).unwrap();
        let index = world.index_of(cyber).unwrap();
        world.units[crate::map::index(index)].shielded = crate::areas::CONVERSION_IMMUNE;
        let (shielded, flare) = (*world.unit(cyber).unwrap(), *world.unit(flare).unwrap());
        assert!(world.convertible(&p, &shielded), "a cyber target ignores the immunity");
        assert!(!world.convertible(&p, &flare), "a flare is never a target");
        assert!(!world.conversion_protected_by(&p, &shielded), "a cyber is never protected");
        // A plain target: the immunity alone stops the priest, the protected conversion
        // pointer's case (the out byte); unshielded it is converted, not protected.
        let plain = world.spawn(2, 3, 6.5, 6.5, None).unwrap();
        let open = *world.unit(plain).unwrap();
        assert!(world.convertible(&p, &open) && !world.conversion_protected_by(&p, &open));
        let index = world.index_of(plain).unwrap();
        world.units[crate::map::index(index)].shielded = crate::areas::CONVERSION_IMMUNE;
        let immune = *world.unit(plain).unwrap();
        assert!(!world.convertible(&p, &immune), "the immunity stops it");
        assert!(world.conversion_protected_by(&p, &immune), "and only the immunity");
        assert!(world.conversion_protected(priest, plain), "as the pointer asks it");
        let poor = crate::units::Unit { mana: 49, ..p };
        assert!(!world.convertible(&poor, &shielded), "short of the cost");
        world.stats_mut(1, 1).ammo_type = -1;
        let p = *world.unit(priest).unwrap();
        assert!(!world.convertible(&p, &shielded), "the family table's entry is 0");
    }

    /// A priest's mana runs on its own countdown (`EEUCBasicPriest::UpdateUnit` 00600664): the
    /// countdown starts at the class's regeneration (3 ms), so the first share comes on the
    /// first update; then one share each 5000 ms (a hundred ticks), never above the maximum. A
    /// land unit (unit class 5) with the same numbers never regenerates.
    #[test]
    fn priests_regenerate_mana_on_their_own_countdown() {
        let mut fixture = Fixture::new();
        fixture.classes[1].unit_class = 13;
        fixture.classes[1].mana_maximum = 20;
        fixture.classes[1].mana_regeneration = 3;
        fixture.classes[2].unit_class = 5;
        fixture.classes[2].mana_maximum = 20;
        fixture.classes[2].mana_regeneration = 3;
        let mut world = fixture.world(5);
        let priest = world.spawn(1, 1, 5.5, 5.5, None).unwrap();
        let hero = world.spawn(1, 2, 8.5, 8.5, None).unwrap();
        let (p, h) = (world.index_of(priest).unwrap(), world.index_of(hero).unwrap());
        assert_eq!(world.unit(priest).unwrap().mana_milliseconds, 3, "the regeneration");
        assert_eq!(world.unit(hero).unwrap().mana_milliseconds, 0, "no clock");
        world.units[crate::map::index(p)].mana = 0;
        world.units[crate::map::index(h)].mana = 0;
        world.cinematic = true;
        world.mana_turn(p);
        assert_eq!(world.unit(priest).unwrap().mana, 0, "nothing in a cinematic");
        world.cinematic = false;
        world.mana_turn(p);
        assert_eq!(world.unit(priest).unwrap().mana, 3, "a share at once");
        assert_eq!(world.unit(priest).unwrap().mana_milliseconds, 5000);
        for _ in 0..99 {
            world.mana_turn(p);
            world.mana_turn(h);
        }
        assert_eq!(world.unit(priest).unwrap().mana, 3, "not before 5000 ms");
        world.mana_turn(p);
        assert_eq!(world.unit(priest).unwrap().mana, 6, "the second share");
        for _ in 0..1000 {
            world.mana_turn(p);
        }
        assert_eq!(world.unit(priest).unwrap().mana, 20, "held at the maximum");
        assert_eq!(world.unit(hero).unwrap().mana, 0, "a hero never regenerates");
    }

    /// A target an area effect shields from conversion (kind 4) is not converted, even by a
    /// certain converter, and the priest pays nothing.
    #[test]
    fn shielded_units_are_not_converted() {
        let mut fixture = Fixture::new();
        fixture.players = 3;
        fixture.classes[1].conversion_chance = 1.0;
        fixture.classes[1].mana_maximum = 100;
        let mut world = fixture.world(5);
        world.set_war(1, 2, true);
        let priest = world.spawn(1, 1, 5.5, 5.5, None).unwrap();
        let target = world.spawn(2, 2, 6.5, 5.5, None).unwrap();
        let (p, t) = (world.index_of(priest).unwrap(), world.index_of(target).unwrap());
        world.units[crate::map::index(t)].shielded = crate::areas::CONVERSION_IMMUNE;
        assert!(!world.attempt_conversion(p, t), "shielded");
        assert_eq!(world.unit(priest).unwrap().mana, 100, "nothing paid");
        assert_eq!(world.unit(target).unwrap().owner, 2, "still its owner's");
    }

    /// A loaded unit's hit points are its ratio of the maximum rounded to nearest after the
    /// margin (`ConvertLoadedRatios` 00616e4d): half of 75 is 37.50001 and gives 38, a third of
    /// 100 gives 33, a tiny ratio 1 and none 0; every whole count comes back from its own ratio.
    #[test]
    fn loaded_hit_points_round_to_nearest() {
        use super::loaded_hit_points;
        for (maximum, ratio, whole) in
            [(75, 0.5f32, 38u32), (100, 1.0 / 3.0, 33), (5, 0.5, 3), (80, 1e-6, 1), (80, 0.0, 0)]
        {
            assert_eq!(loaded_hit_points(maximum, ratio), whole, "{ratio} of {maximum}");
        }
        for points in 1..=1500u16 {
            let ratio = f32::from(points) / 1500.0;
            assert_eq!(loaded_hit_points(1500, ratio), u32::from(points), "as saved");
        }
    }

    /// A whole unit of a seat a person took from a file's computer player: its ratio 1.0 saved
    /// again as the word 0x3f800000 over the maximum, then multiplied back. The expected hit
    /// points are the original's own, from its out-of-sync dump after tick 0 of a scenario it
    /// loaded with a person on its computer player's seat (`cargo oracle hunt`, 2026-12-22).
    #[test]
    fn a_replaced_seat_s_units_are_saved_twice() {
        use super::{loaded_hit_points, resaved_ratio};
        for (maximum, dumped) in [
            (1000, 1_065_353_280u32),
            (1250, 1_065_353_216),
            (265, 1_065_353_216),
            (325, 1_065_353_280),
            (315, 1_065_353_216),
        ] {
            let ratio = resaved_ratio(maximum, 1.0);
            assert_eq!(loaded_hit_points(maximum, ratio), dumped, "of {maximum}");
        }
        assert_eq!(resaved_ratio(1000, 0.0).to_bits(), 0, "nothing stays nothing");
        // Below 0 too, and one that rounds to 0 is 1 there (00616e4d).
        assert_eq!(super::loaded_health(1000, -0.012), -12);
        assert_eq!((super::loaded_health(1000, 0.0), super::loaded_health(10, -0.01)), (0, 1));
        assert!(resaved_ratio(1000, -0.5) < 0.0, "a negative word divided");
        assert_eq!(resaved_ratio(0, 1.0).to_bits(), 0, "no maximum, no ratio");
    }

    /// A garrison of a seat a person took from a file's computer player has a count of about a
    /// thousand million, over its room; saved, it is read back as near as the ratio's `f32` has
    /// it. No other count above the room is one, nor is a ratio that is no share.
    #[test]
    fn a_replaced_garrison_is_over_its_room() {
        use super::{RESAVED_LEAST, holds, loaded_ratio, recorded_count, resaved_ratio};
        for room in [1u32, 2, 5, 25, 1000] {
            for count in 1..=room {
                #[allow(clippy::cast_precision_loss, reason = "at most 1,000")]
                let ratio = count as f32 / room as f32;
                // One less where the quotient rounds below it, as every count has.
                let read = recorded_count(room, ratio).expect("a share");
                assert!(read == count || read + 1 == count, "{count} of {room}: {read}");
                let left = loaded_ratio(room, resaved_ratio(room, ratio));
                assert!(left >= RESAVED_LEAST && holds(room, left), "{count} of {room}: {left}");
                let again = crate::save_record::ratio(left, room);
                let again = recorded_count(room, again).expect("saved and read again");
                assert!(again.abs_diff(left) <= 128, "{left} came back {again}");
            }
            assert!(!holds(room, room + 1), "one too many");
            for ratio in [1.5, -0.5, f32::NAN, f32::INFINITY] {
                assert!(room == 1 || recorded_count(room, ratio).is_none(), "{ratio} of {room}");
            }
        }
    }

    /// A loaded unit's mana is its ratio of the maximum, floored after the 1e-5 margin
    /// (`ConvertLoadedRatios` 005e5e7a): 0.5 of 75 is 37, 0.7 of 10 is 7 (the float 0.7 gives
    /// 6.9999999, which the margin lifts), a tiny ratio gives 1, none gives 0; a priest's countdown comes from the
    /// file, while a class with no regeneration keeps none.
    #[test]
    fn loaded_mana_is_a_ratio_of_the_maximum() {
        let mut fixture = Fixture::new();
        fixture.classes[1].unit_class = 13;
        fixture.classes[1].mana_maximum = 75;
        fixture.classes[1].mana_regeneration = 3;
        fixture.classes[2].mana_maximum = 10;
        let mut world = fixture.world(5);
        let priest = world.spawn(1, 1, 5.5, 5.5, None).unwrap();
        let other = world.spawn(1, 2, 7.5, 5.5, None).unwrap();
        for (ratio, mana) in [(0.5f32, 37u32), (1.0, 75), (0.0001, 1), (0.0, 0)] {
            assert!(world.restore_mana(priest, ratio, 1234));
            assert_eq!(world.unit(priest).unwrap().mana, mana, "{ratio}");
            assert_eq!(world.unit(priest).unwrap().mana_milliseconds, 1234, "the file's countdown");
        }
        assert!(world.restore_mana(other, 0.7, 4000));
        assert_eq!(world.unit(other).unwrap().mana, 7, "the margin lifts 6.9999999");
        assert_eq!(world.unit(other).unwrap().mana_milliseconds, 0, "no clock to restore");
        assert!(!world.restore_mana(0x0100_7fff, 1.0, 0), "no such unit");
    }
}
