//! The team population bonus of wonder power 4 (`notes/players.md` 10.4): applied by
//! `EEWorld::ApplyTeamPopulationBonus_0052d3fe` and withdrawn by its mirror `FUN_00530d4b`.
//!
//! For each player slot from 1 that holds a player, with `holds(p)` meaning that player `p`'s
//! wonder power list (`EEPlayer+0x8ec`) holds power 4:
//!
//! - a holder gains `trunc(row36.first × share)` unless some other player it is at war with
//!   (its stance `+0x9e4` is 1) holds the power too, in which case nothing changes;
//! - anyone else walks the other players in slot order: a holder it is at peace with (stance
//!   0) sets the tally to 1, unless it is already -1, which ends the walk with no change; a
//!   holder it is at war with sets it to -1, unless it is 1, which makes it 0 and ends the
//!   walk. A tally of 1 gains as a holder does; -1 loses `trunc(row36.second × share)`.
//!
//! `share` is the world's even share of the population limit (`DAT_009183d4`), `row36` is
//! `dbworld` row 36 (0.2 and 0.2 in the user's data), the product is the x87's `fld` and
//! `fimul` and the rounding `FUN_0053ba92`, which truncates toward zero. The withdrawal is the
//! same walk with the signs turned round, so withdrawing and applying again over the same
//! stances changes nothing: which is all a stance change does to the bonus, since
//! `SetDiplomaticStanceToward` (0055b8e1, read from the disassembly at 0055bb4c) stores the new
//! stance before it withdraws and applies **[sure]**. The bonus moves only when power 4 is
//! gained (`FUN_005564fb`, withdraw, add 4 to the list, apply) and when the population limit
//! or the player count is set (`FUN_005311af`, `FUN_005311f1`: every bonus zeroed, then
//! applied). `crate::wonders` passes the holders as power 4 is gained or lost
//! ([`World::population_holders`]).

use crate::world::{PLAYER_COUNT_MAX, World};

/// `dbworld` row 36's first float, the share gained (`DAT_00917bb8 + 0x3f0`).
const GAIN: f32 = 0.2;
/// Row 36's second float, the share lost (`DAT_00917bb8 + 0x3f4`).
const LOSS: f32 = 0.2;

/// What the walk decides for one player: gain, lose, or nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Change {
    Gain,
    Loss,
    None,
}

impl World<'_> {
    /// Applies the team bonus for the players in `holders` (a bit per slot: those whose wonder
    /// power list holds power 4), as `ApplyTeamPopulationBonus_0052d3fe` does.
    pub fn apply_team_bonus(&mut self, holders: u32) {
        self.team_bonus(holders, 1);
    }

    /// Withdraws it, as `FUN_00530d4b` does before the holders or the stances change.
    pub fn withdraw_team_bonus(&mut self, holders: u32) {
        self.team_bonus(holders, -1);
    }

    fn team_bonus(&mut self, holders: u32, sign: i32) {
        assert!(sign == 1 || sign == -1, "apply or withdraw");
        assert!(holders >> PLAYER_COUNT_MAX == 0, "only slots hold powers");
        let share = self.population_even_share();
        for player in 1..self.players_in_use.min(self.player_count()) {
            if self.player(player).is_none() {
                continue;
            }
            let (factor, sign) = match self.team_change(player, holders) {
                Change::Gain => (GAIN, sign),
                Change::Loss => (LOSS, -sign),
                Change::None => continue,
            };
            let amount = truncate(f64::from(factor) * f64::from(share));
            let bonus = &mut self.population_bonus[usize::from(player)];
            *bonus = bonus.wrapping_add(sign.wrapping_mul(amount));
        }
    }

    /// The walk for one player (the loop body of `FUN_0052d3fe`).
    fn team_change(&self, player: u8, holders: u32) -> Change {
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player slot");
        let holds = |p: u8| holders >> p & 1 == 1;
        let in_use = self.players_in_use.min(self.player_count());
        let others = (1..in_use).filter(|q| *q != player && self.player(*q).is_some());
        if holds(player) {
            let rival = others.clone().any(|q| self.at_war(player, q) && holds(q));
            return if rival { Change::None } else { Change::Gain };
        }
        let mut tally = 0i8;
        for other in others.filter(|q| holds(*q)) {
            if self.at_war(player, other) {
                if tally > 0 {
                    tally = 0;
                    break;
                }
                tally = -1;
            } else {
                if tally < 0 {
                    return Change::None;
                }
                tally = 1;
            }
        }
        assert!((-1..=1).contains(&tally), "a tally of one step");
        match tally {
            1 => Change::Gain,
            -1 => Change::Loss,
            _ => Change::None,
        }
    }
}

/// `FUN_0053ba92` on a value the x87 holds: rounded to nearest, then moved one toward zero
/// when that went past it, which is truncation toward zero.
#[allow(clippy::cast_possible_truncation, reason = "a share of at most 1200, checked")]
fn truncate(value: f64) -> i32 {
    assert!(value.abs() < 1.0e9, "a population, far within the integers");
    // Rust's float-to-integer cast truncates toward zero, as the x87 sequence does.
    let truncated = value as i32;
    assert!(f64::from(truncated).abs() <= value.abs(), "toward zero");
    truncated
}

#[cfg(test)]
mod tests {
    use crate::world::tests::Fixture;

    /// Three players with a limit of 300 (a share of 100). Player 1 holds power 4 and is at
    /// peace with player 2 and at war with player 3: 1 gains 20 (0.2 × 100), 2, at peace with
    /// a holder, gains 20, and 3, at war with one, loses 20. Withdrawing puts every bonus
    /// back. When 3 holds the power too, 1 (at war with a holder) gains nothing, 3 nothing for
    /// the same reason, and 2, at peace with 1 and at war with 3 in slot order, ends at 0.
    #[test]
    fn the_bonus_follows_the_holders_and_the_stances() {
        let mut fixture = Fixture::new();
        fixture.players = 4;
        let mut world = fixture.world(1);
        world.set_population_limit(300);
        for (a, b, war) in [(1, 2, false), (2, 1, false), (1, 3, true), (3, 1, true)] {
            world.set_war(a, b, war);
        }
        world.set_war(2, 3, true);
        world.set_war(3, 2, true);
        let before = world.population_bonus;
        world.apply_team_bonus(0b10);
        assert_eq!(world.population_bonus[1..4], [20, 20, -20]);
        world.withdraw_team_bonus(0b10);
        assert_eq!(world.population_bonus, before, "withdrawn exactly");
        world.apply_team_bonus(0b1010);
        assert_eq!(world.population_bonus[1..4], [0, 0, 0]);
    }

    /// The walk and the share are the players in use's (`+0xcc`), not every slot the file has:
    /// with three of four in use a limit of 300 shares 150, player 2 at peace with the holder
    /// gains 30 as the holder does, and player 3, past the players in use, nothing.
    #[test]
    fn the_bonus_counts_the_players_in_use() {
        let mut fixture = Fixture::new();
        fixture.players = 4;
        let mut world = fixture.world(1);
        world.set_population_limit(300);
        world.set_players_in_use(3);
        assert_eq!(world.players_in_use(), 3, "fewer than the slots");
        for (a, b) in [(1, 2), (2, 1), (1, 3), (3, 1), (2, 3), (3, 2)] {
            world.set_war(a, b, false);
        }
        world.apply_team_bonus(0b10);
        assert_eq!(world.population_bonus[1..4], [30, 30, 0], "a fifth of 150");
        assert_eq!(world.population_cap(1), Some(180), "over the share");
    }

    /// A stance change withdraws and applies over the stance already stored (0055b8e1), so it
    /// never moves the bonus: the walks cancel whatever the holders.
    #[test]
    fn withdraw_then_apply_cancels() {
        let mut fixture = Fixture::new();
        fixture.players = 4;
        let mut world = fixture.world(1);
        world.set_population_limit(500);
        for holders in [0, 0b10, 0b110, 0b1110] {
            let before = world.population_bonus;
            world.withdraw_team_bonus(holders);
            world.apply_team_bonus(holders);
            assert_eq!(world.population_bonus, before, "holders {holders:#b}");
        }
        assert_eq!(super::truncate(f64::from(0.2f32) * 166.0), 33, "toward zero");
    }
}
