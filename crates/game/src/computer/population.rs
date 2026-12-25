//! The population target (`EEComputerPlayer::ComputePopulationTarget` 0042f7a5, every 60 s;
//! `notes/computer_players.md` 3.1): a computer player's population cap follows the largest
//! human population. Its class answers the target for the population cap (slot 31, 004311b9),
//! so the engine's training test and the economy's citizens wanted both plan against it.
//!
//! The target mixes the player's own cap with the largest population among the human players
//! (each held to the own cap), weighted by attributes 92 and 93's third values (2.4 and 0.6),
//! rounded, then scaled by attribute 98 for the difficulty (0.7, 0.9, 1.4) and rounded again.
//! A human's population is `CountPopulation(1, 1)` (00556e11): the units made this tick and
//! those held in a Fortress count too.
//! With its Ignore toggle on, a player trains against its own cap at once and its target waits
//! as it was, in force again the moment the toggle goes off. The target is the own cap too in a
//! deathmatch and while a team it is not in holds the wonders to win (the teams at 0x918300,
//! `HasEnoughWonders` 0052c3a0).
//!
//! A game without a population limit has no target, as it has no cap **[port]**.

use super::{Computer, Computers};
use crate::scalar::X87;
use crate::world::World;

/// How often the target is recomputed (`+0xee4`, re-armed 60 000 ms after each pass).
pub(super) const POPULATION_MILLISECONDS: u32 = 60_000;

impl Computers<'_> {
    /// When due, recomputes `computer`'s population target and gives it to the world.
    pub(super) fn population(&self, computer: &mut Computer, world: &mut World<'_>, now: u32) {
        if now < computer.population_ms {
            return;
        }
        // With Ignore on the pass leaves the target as it was (0042f7a5 returns at once); the
        // cap passes it by meanwhile ([`World::population_cap`]).
        let target = self.population_target(world, computer.player);
        let ignoring = world.ai_toggle(computer.player, crate::world::AI_IGNORE);
        if !ignoring {
            world.set_population_target(computer.player, target);
        }
        computer.population_ms = now.saturating_add(POPULATION_MILLISECONDS);
        assert!(computer.population_ms > now, "the next pass is ahead");
        assert!(target.is_none() || world.base_population_cap(computer.player).is_some());
        assert!(!ignoring || target.is_none(), "no target while ignoring");
        assert!(target.is_none() || world.population_cap(computer.player) == target, "in force");
    }

    /// The largest population among the human players (those no computer plays), each
    /// `CountPopulation(1, 1)` held to `own`; 0 with none, and with none above it (the largest
    /// starts from 0 and the two are compared signed, 0042f7a5).
    fn largest_human(&self, world: &World<'_>, own: u32) -> u32 {
        let signed = i32::try_from(own).unwrap_or(i32::MAX);
        let largest = (1..world.players_in_use())
            .filter(|p| world.player(*p).is_some())
            .filter(|p| self.mask >> p & 1 == 0)
            .map(|p| world.count_population(p, true, true).min(signed))
            .fold(0, i32::max);
        let largest = u32::try_from(largest).expect("0 at least");
        assert!(largest <= own, "held to the own cap");
        assert!(world.player_count() as usize <= crate::world::PLAYER_COUNT_MAX, "slots");
        largest
    }

    /// `player`'s population target; `None` keeps its own cap (no limit, or Ignore on).
    pub(super) fn population_target(&self, world: &World<'_>, player: u8) -> Option<u32> {
        if world.ai_toggle(player, crate::world::AI_IGNORE) {
            return None;
        }
        let own = world.base_population_cap(player)?;
        if self.deathmatch || super::wonder_response::other_team_wins(world, player) {
            return Some(own);
        }
        let other = self.largest_human(world, own);
        let (weight_other, weight_own) = (self.attributes[92].third, self.attributes[93].third);
        let total = weight_other + weight_own;
        // Weights that sum to nothing would divide by zero; keep the own cap then.
        if !(total.is_finite() && total > 0.0) {
            return Some(own);
        }
        // On the x87 stack (0042f8c1, disassembled): `fild` each population, `fmul` its weight,
        // `faddp`, over the weights' sum, then one store and `fistp`.
        let mixed = (X87::load_double(f64::from(own)) * weight_own
            + X87::load_double(f64::from(other)) * weight_other)
            / (X87::load(weight_own) + weight_other);
        let mixed = crate::scalar::round_ties_even(mixed.store().clamp(0.0, 1.0e6));
        // Attribute 98 is a whole percentage per difficulty (the hard slot truncated at load).
        #[allow(clippy::cast_possible_truncation, reason = "a whole percentage")]
        let percent = self.by_difficulty(super::LIMIT_SHARE) as i32;
        // `GetPopulationLimitAdjustment` (00431163) leaves `fild` percent × 0.01f unrounded,
        // `fimul` the mix, then one store and `fistp`.
        let scaled =
            X87::load_double(f64::from(percent)) * 0.01f32 * X87::load_double(f64::from(mixed));
        let target = crate::scalar::round_ties_even(scaled.store().clamp(0.0, 1.0e7));
        let target = u32::try_from(target).expect("clamped non-negative");
        assert!(mixed >= 0, "a population");
        assert!(percent >= 0 || target == 0, "a negative percentage clamps to nothing");
        // With non-negative weights the mix lies between the two populations.
        assert!(
            weight_other < 0.0
                || weight_own < 0.0
                || mixed <= i32::try_from(own).unwrap_or(i32::MAX),
            "a mix of populations held to the own cap"
        );
        assert!(other <= own, "the human population is held to the own cap");
        Some(target)
    }
}
