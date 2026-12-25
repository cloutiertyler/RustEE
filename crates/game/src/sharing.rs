//! Shared sight between allies (`notes/players.md` 9).
//!
//! Each player keeps a list of the players that see what it sees (`EEPlayer+0x888`) and a
//! shared line-of-sight flag (`+0xb3f`, on unless a scenario's player panel clears it). When a
//! player sees or stops seeing a tile (`EEPlayer::SeeTile` 00559153, `UnseeTile` 00555ef7)
//! and its flag is on, every player in its list whose flag is on does the same. The list holds
//! the players at peace with it both ways: it is built so when a game is loaded
//! (`EEPPlayerHelper::Restore` 0053efc5, from `IsMutuallyNonHostile_00513b62`) and kept so as
//! stances change (`EEPlayer::SetDiplomaticStanceToward` 0055b8e1), which first withdraws the
//! sight of both players' units, changes both lists and restores it, so that every tile's
//! counters stay balanced.
//!
//! The port derives the list from the stances and the flags instead of storing it
//! ([`World::sight_sharers`]), and keeps the counters balanced the same way: whatever changes
//! who shares (a stance, a flag) withdraws the sight of the players concerned first and
//! restores it after. The world's own slot shares with nobody. As a giver this is the
//! original's: its units lay no sight, since a unit's slot 15 and 26 ask its owner's sight
//! (`+0x466`, `crate::sight`), which is off for the world. As a receiver the original may
//! differ: `EEPPlayerHelper::Restore` (0053efc5) lists every pair of players, the world's slot
//! among them, that `IsMutuallyNonHostile_00513b62` and whose receiver's `+0xb3f` is on, and a
//! stance change touching the world's slot leaves the lists alone (`SetDiplomaticStanceToward`
//! 0055b8e1 asks both players' `+0x466`). The world's counters so raised are read by nothing
//! that decides: every question of what a player with its sight off sees answers yes before
//! the counters (`IsUnitVisibleToPlayer_00631b64`, `crate::triggers::conditions`), and the
//! checksum holds no counters. **[gap: the world's tiles-explored statistic (`SeeTile`
//! 00559153's event 0x18) would count them]**.
//!
//! `EEPlayer::AddSightSharer` (005545e3) and `RemoveSightSharer` (00559472), the wonder power
//! 5's lending of enemy buildings' sight, are derived the same way (`World::lent_sight`), and
//! [`World::relending`] withdraws and restores the lender's buildings around their changes. The
//! per-player memory of objects (`FUN_0040e41e`) is `crate::remembered`'s.

use crate::world::{PLAYER_COUNT_MAX, World};

const _: () = assert!(PLAYER_COUNT_MAX < 32, "a bit a slot in a word");

/// The players of `mask`, a bit each, in slot order.
pub(crate) fn each_player(mask: u32) -> impl Iterator<Item = u8> + Clone {
    (0u8..).take(PLAYER_COUNT_MAX).filter(move |p| mask >> p & 1 == 1)
}

impl World<'_> {
    /// The players who see what `owner`'s units see, a bit each: those at peace with it both
    /// ways, other than itself and the world's slot, when both share sight.
    pub(crate) fn sight_sharers(&self, owner: u8) -> u32 {
        let own = &self.players[usize::from(owner)];
        if owner == 0 || !own.shared_sight || !own.present {
            return 0;
        }
        let mut sharers = 0u32;
        for other in 1..PLAYER_COUNT_MAX {
            let player = &self.players[other];
            let peace = own.enemies >> other & 1 == 0 && player.enemies >> owner & 1 == 0;
            if other != usize::from(owner) && player.present && player.shared_sight && peace {
                sharers |= 1 << other;
            }
        }
        assert_eq!(sharers & 1, 0, "the world's slot shares with nobody");
        assert_eq!(sharers >> owner & 1, 0, "a player is not its own sharer");
        sharers
    }

    /// Every unit of `player` on the map stops seeing (`see` false) or sees again, for its
    /// owner and the owner's sharers as they stand: the living, and the bodies not yet deleted,
    /// which still see their footprints (`crate::sight`) and are still in the player's list.
    fn player_sight(&mut self, player: u8, see: bool) {
        for index in 0..self.unit_count {
            let unit = self.units[crate::map::index(index)];
            if !unit.deleted && !unit.held && unit.owner == player {
                self.sight(index, see);
            }
        }
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player slot");
        assert!(self.unit_count as usize <= self.units.len(), "units of the storage");
    }

    /// Runs `change`, which may change who shares sight with whom among `players`, with the sight
    /// of each one's units withdrawn before it and restored after, a player at a time as they
    /// are given (0055b99d to 0055ba4a, 0055bab1 to 0055bb1f).
    ///
    /// With `events`, the players' attack events are hidden before and every one they list is
    /// shown after. Only a peace made mutual and the shared-sight flag do so
    /// (`HideEvents_0055f342`, `ShowEvents_0055efae`). A peace broken moves the units' sight
    /// alone, so a former ally keeps the tile of an attack shown as they parted, and no attack
    /// that has run out is seen again.
    ///
    /// Withdrawing and restoring is not without effect even where nobody's sharing changes: a
    /// wonder is seen by every player and by each one's allies of that moment
    /// (`World::wonder_sight`), who may be others than when it was last laid. So this runs only
    /// where the original does.
    pub(crate) fn resharing(
        &mut self,
        players: impl Iterator<Item = u8> + Clone,
        events: bool,
        change: &mut dyn FnMut(&mut Self),
    ) {
        let before: [u32; PLAYER_COUNT_MAX] =
            core::array::from_fn(|p| u8::try_from(p).map_or(0, |p| self.sight_sharers(p)));
        for player in players.clone() {
            self.player_sight(player, false);
            if events {
                self.events_sight(1 << player, false);
            }
        }
        let count = self.unit_count;
        change(self);
        assert_eq!(self.unit_count, count, "a stance or a flag makes no unit");
        for player in players.clone() {
            self.player_sight(player, true);
            if events {
                self.events_sight(1 << player, true);
            }
        }
        let named = players.fold(0u32, |named, player| named | 1 << player);
        assert!(named >> PLAYER_COUNT_MAX == 0, "players of the slots");
        assert!(
            (0u8..).zip(before).all(|(p, was)| named >> p & 1 == 1 || was == self.sight_sharers(p)),
            "only the players named change whom they share with"
        );
    }

    /// Runs `change`, which changes to whom `lender`'s buildings lend their footprints, with
    /// the sight of its buildings alone withdrawn before it and restored after
    /// (`AddSightSharer_005545e3`, `RemoveSightSharer_00559472`: class slot 21 picks them). The
    /// original does so once an entry; doing it once for all of them counts the same, since a
    /// second withdrawal takes back exactly what the restoring before it laid.
    pub(crate) fn relending(&mut self, lender: u8, change: &mut dyn FnMut(&mut Self)) {
        assert!(lender != 0, "the world's slot lends nothing");
        let sharers = self.sight_sharers(lender);
        let count = self.unit_count;
        self.buildings_sight(lender, false);
        change(self);
        self.buildings_sight(lender, true);
        assert_eq!(self.unit_count, count, "a loan makes no unit");
        assert_eq!(self.sight_sharers(lender), sharers, "a loan makes no ally");
    }

    /// Every building of `player` stops seeing, or sees again.
    fn buildings_sight(&mut self, player: u8, see: bool) {
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player slot");
        for index in 0..self.unit_count {
            let unit = self.units[crate::map::index(index)];
            let stands = !unit.deleted && !unit.held && unit.owner == player;
            if stands && crate::units::is_building(self.class_of(&unit)) {
                self.sight(index, see);
            }
        }
        assert!(self.unit_count as usize <= self.units.len(), "units of the storage");
    }

    /// Turns `player`'s shared line of sight on or off (`FUN_0055bbed`, from the scenario
    /// editor's player panel; a scenario stores it). Its units' sight, and that of every
    /// player sharing with it either way, is withdrawn and restored around the change, so the
    /// counters stay balanced **[port: the original withdraws only the player's own units]**.
    pub fn set_shared_sight(&mut self, player: u8, on: bool) {
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player slot");
        let was = self.players[usize::from(player)].shared_sight;
        if was == on {
            return;
        }
        self.players[usize::from(player)].shared_sight = true;
        let reach = self.sight_sharers(player) | 1 << player;
        self.players[usize::from(player)].shared_sight = was;
        self.resharing(each_player(reach), true, &mut |world| {
            world.players[usize::from(player)].shared_sight = on;
        });
        assert_eq!(self.players[usize::from(player)].shared_sight, on, "set");
    }
}

#[cfg(test)]
mod tests {
    use crate::world::World;
    use crate::world::tests::Fixture;

    /// Whether `player` sees tile `(x, y)` now: its counter is 2 or more.
    fn seen(world: &World<'_>, player: u8, (x, y): (u32, u32)) -> bool {
        world.map.visibility(u32::from(player), x, y) >= 2
    }

    /// Two allied players (1 and 2) and an enemy (3), each with a fighter seeing 3 tiles: the
    /// ally sees round its ally's fighter and the enemy does not; breaking the alliance takes
    /// that sight away and leaves each player its own, and making peace again gives it back.
    /// With the shared flag off for one ally, neither sees the other's.
    #[test]
    fn allies_see_what_each_other_see() {
        let mut fixture = Fixture::sized(24);
        fixture.players = 4;
        let mut world = fixture.world(4);
        for (a, b) in [(1, 2), (2, 1)] {
            world.set_war(a, b, false);
        }
        world.spawn(1, 1, 18.5, 18.5, None).unwrap();
        world.spawn(2, 1, 30.5, 30.5, None).unwrap();
        world.spawn(3, 1, 18.5, 30.5, None).unwrap();
        assert!(seen(&world, 2, (18, 18)), "the ally sees round player 1's fighter");
        assert!(seen(&world, 1, (30, 30)), "and player 1 round its ally's");
        assert!(!seen(&world, 3, (18, 18)), "the enemy does not");
        assert!(!seen(&world, 1, (18, 30)), "nor does anyone see the enemy's");
        world.set_war(1, 2, true);
        assert!(!seen(&world, 2, (18, 18)) && !seen(&world, 1, (30, 30)), "war ends the sharing");
        assert!(seen(&world, 1, (18, 18)) && seen(&world, 2, (30, 30)), "each keeps its own");
        world.set_war(1, 2, false);
        assert!(seen(&world, 2, (18, 18)) && seen(&world, 1, (30, 30)), "peace restores it");
        world.set_shared_sight(2, false);
        assert!(!seen(&world, 2, (18, 18)) && !seen(&world, 1, (30, 30)), "off for one, both");
        assert!(seen(&world, 2, (30, 30)), "its own sight stays");
        world.set_shared_sight(2, true);
        assert!(seen(&world, 2, (18, 18)), "on again");
        assert_eq!(world.sight_sharers(0), 0, "the world shares with nobody");
        assert_eq!(world.sight_sharers(1), 1 << 2, "player 1 shares with its ally alone");
    }

    /// An ally's fighter walking away takes its shared sight with it: the tiles it left are
    /// explored but seen by neither player, and the ally sees where it stands.
    #[test]
    fn an_allys_departing_sight_is_withdrawn() {
        let mut fixture = Fixture::sized(24);
        fixture.players = 3;
        let mut world = fixture.world(3);
        for (a, b) in [(1, 2), (2, 1)] {
            world.set_war(a, b, false);
        }
        let fighter = world.spawn(1, 1, 18.5, 18.5, None).unwrap();
        assert!(seen(&world, 2, (18, 18)), "seen through the ally");
        world.order_move(1, fighter, (30, 30));
        for _ in 0..400 {
            world.step();
        }
        let at = world.unit(fighter).unwrap().tile();
        assert!(at.0 > 26 && at.1 > 26, "it walked away");
        assert!(
            !seen(&world, 2, (18, 18)) && !seen(&world, 1, (18, 18)),
            "nobody sees where it was"
        );
        assert!(world.explored(2, (18, 18)), "but the ally explored it");
        assert!(seen(&world, 2, at), "the ally sees where it is");
    }
}
