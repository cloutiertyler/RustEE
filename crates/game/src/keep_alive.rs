//! The units that keep each player in the game, as the original keeps their count: a running
//! count at `EEPlayer + 0xb14` that the victory check reads (`notes/players.md` 1 and 9.6).
//!
//! **What changes it** **[sure, read in the disassembly]**:
//!
//! - `EEPlayer::AddUnit` (005549d1, at 00554aab..00554ad2) adds one for a unit of a keeping
//!   class (`dbobjects` `keeps_player_alive`, `class+0x60d`) that is no building (class slot
//!   0x54) and no part of another (`+0x1cc`). It runs as the unit joins its owner, at the tick's
//!   end for one made in a tick (`crate::active`), and not at all for one killed before then.
//! - `EEPlayer::OnUnitGained` (00555ce7, at 00555d66..00555d87) adds one for a building of a
//!   keeping class that is no part of another, whatever else. It is reached from
//!   `SetConstructionFinished_005eff65` as a site is finished, as a unit made or rebuilt
//!   finished is gained (`crate::eviction`), and as trigger attribute 16 finishes a site
//!   (`crate::construction_finished`).
//! - `EEPlayer::OnUnitKilled` (0055c397, at 0055c3d6..0055c404) takes one off for a unit of a
//!   keeping class that is no part of another and is finished if it is a building: every kill,
//!   a replacement's silent one included (`EEComplexUnit::Kill` 005ed43f).
//! - `CountPopulationAndKeepAliveUnits` (005554fb, `EEPlayer` slot 2) counts afresh: the
//!   player's units with hit points of a keeping class, no part of another, finished if built.
//!   Its one caller is the post-load `EEPlayer::Update` (0055a091, slot 8, at 0055a27f), which
//!   `CreatePlayers_0052f327` runs for every player as a file loads, after the towns and the
//!   wonders and before the patrol points.
//! - `EEPlayer::Load` reads the word (005578f2, 00557fc3, 00558719, by version) and
//!   `EEPlayer::Save` writes it (0055ad45); `InitializeState` (00557428) clears it. Nothing else
//!   writes it.
//!
//! So between loads the count runs on its own: a unit killed in the tick it was made is taken
//! off at once and added back at the tick's end (`AddUnit` asks nothing of its hit points),
//! and a building made finished without being gained is never counted. A simple object of a
//! keeping class (unit class 0 or 1, as the street lamps of "Jewel in the East", class 441) struck
//! to no hit points is felled, not killed (`EEUnit::TakeDamage` 006172bc, 00617598..006175a8;
//! [`World::fell`]): no `OnUnitKilled` takes it off, so the running count stays one above a fresh
//! count from then on, in the original as in the port (Jewel's player 3 from tick 4291).
//! The victory check (`FUN_00531913`, 00531a59..00531a69) conquers a player still in whose
//! count is below 1 when the game's conquest setting (`+0xb96`) is on.
//!
//! **The users' files** hold a lower count than a fresh count in some long games (by up to 72
//! in "frozen 2"), with the population (`+0xb10`) the same: a source of the difference beyond
//! the cases above was not found **[gap]** (`notes/saved-games-format.md` 10).

use crate::units::{Unit, is_building};
use crate::world::{PLAYER_COUNT_MAX, World};

impl World<'_> {
    /// Whether `unit` is of a keeping class and no part of another, the test the three hooks
    /// share.
    fn keeping(&self, unit: &Unit) -> bool {
        let keeps = self.class_of(unit).keeps_player_alive && unit.container == 0;
        assert!(usize::from(unit.owner) < PLAYER_COUNT_MAX, "a player slot");
        assert!(!keeps || self.class_of(unit).keeps_player_alive, "a keeping class");
        keeps
    }

    /// `EEPlayer::AddUnit`'s part (005549d1): unit `index` joins its owner.
    pub(crate) fn keeper_added(&mut self, index: u32) {
        let unit = self.units[crate::map::index(index)];
        assert!(index < self.unit_count, "a unit of the table");
        if self.keeping(&unit) && !is_building(self.class_of(&unit)) {
            self.change_keepers(unit.owner, 1);
        }
    }

    /// `EEPlayer::OnUnitGained`'s part (00555ce7): unit `index` gained by its owner.
    pub(crate) fn keeper_gained(&mut self, index: u32) {
        let unit = self.units[crate::map::index(index)];
        assert!(index < self.unit_count, "a unit of the table");
        if self.keeping(&unit) && is_building(self.class_of(&unit)) {
            self.change_keepers(unit.owner, 1);
        }
        assert!(usize::from(unit.owner) < PLAYER_COUNT_MAX, "a player slot");
        // Whatever else the House is, the morale around it counts again (00555ce7).
        if unit.class == crate::building_morale::HOUSE {
            self.mark_houses(unit.owner);
        }
    }

    /// `EEPlayer::OnUnitKilled`'s part (0055c397): `unit`, as it was before its kill, lost by
    /// its owner.
    pub(crate) fn keeper_killed(&mut self, unit: &Unit) {
        let finished = !is_building(self.class_of(unit)) || !unit.foundation;
        if self.keeping(unit) && finished {
            self.change_keepers(unit.owner, -1);
        }
        // An unfinished House's kill marks the effects too (0055c397).
        if unit.class == crate::building_morale::HOUSE {
            self.mark_houses(unit.owner);
        }
        assert!(usize::from(unit.owner) < PLAYER_COUNT_MAX, "a player slot");
    }

    /// A unit rebuilt in its slot (`crate::rebuilt`), `old` as it was: the old unit's kill, and,
    /// when no tick's end will add the new one, the new one's `AddUnit`. A finished building's
    /// gain is its caller's ([`World::keeper_gained`]).
    pub(crate) fn keeper_rebuilt(&mut self, index: u32, old: &Unit) {
        assert!(index < self.unit_count, "a unit of the table");
        self.keeper_killed(old);
        let unit = self.units[crate::map::index(index)];
        if !unit.rebuilt {
            self.keeper_added(index);
        }
        assert!(!unit.rebuilt || self.added.ticking, "only a tick's end adds it later");
    }

    fn change_keepers(&mut self, player: u8, by: i32) {
        let count = &mut self.keep_alive[usize::from(player)];
        let before = *count;
        *count = count.wrapping_add(by);
        assert!(by == 1 || by == -1, "one at a time");
        assert_ne!(*count, before, "changed");
    }

    /// `CountPopulationAndKeepAliveUnits` (005554fb): every player's count afresh, as the
    /// post-load `EEPlayer::Update` makes it.
    pub(crate) fn recount_keepers(&mut self) {
        let mut counts = [0i32; PLAYER_COUNT_MAX];
        for (_, unit) in self.kept_units() {
            let alive = unit.alive && unit.hit_points > 0;
            let finished = !is_building(self.class_of(unit)) || !unit.foundation;
            if alive && finished && self.keeping(unit) {
                counts[usize::from(unit.owner)] += 1;
            }
        }
        let units = i32::try_from(self.unit_count).expect("a bounded table");
        assert!(counts.iter().sum::<i32>() <= units, "each unit counted once");
        assert!(counts.iter().all(|c| *c >= 0), "a count");
        self.keep_alive = counts;
    }

    /// Each player's count (`+0xb14`), which the victory check reads.
    pub(crate) fn keepers(&self) -> [i32; PLAYER_COUNT_MAX] {
        let counts = self.keep_alive;
        let units = i32::try_from(self.unit_count).expect("a bounded table");
        assert!(counts.iter().all(|c| *c <= units), "at most every unit");
        counts
    }

    /// Sets the counts a save holds (`crate::save`).
    pub(crate) fn set_keepers(&mut self, counts: [i32; PLAYER_COUNT_MAX]) {
        let units = i32::try_from(self.unit_count).expect("a bounded table");
        assert!(counts.iter().all(|c| *c <= units), "at most every unit");
        self.keep_alive = counts;
        assert_eq!(self.keep_alive, counts, "as saved");
    }
}

#[cfg(test)]
mod tests {
    use crate::world::tests::Fixture;

    /// A keeper made and killed in one tick is taken off by its `OnUnitKilled` at once and counted
    /// back by its `AddUnit` at the tick's end, which asks nothing of its hit points (005549d1),
    /// so after the tick the running count is a fresh count again.
    #[test]
    fn a_keeper_killed_in_the_tick_it_was_made_is_counted_back_at_its_end() {
        let mut fixture = Fixture::new();
        fixture.players = 3;
        fixture.classes[1].keeps_player_alive = true;
        let mut world = fixture.world(4);
        world.spawn(1, 1, 4.5, 6.5, None).unwrap();
        world.spawn(1, 1, 4.5, 8.5, None).unwrap();
        world.spawn(2, 1, 8.5, 6.5, None).unwrap();
        world.step();
        assert_eq!(world.keepers()[1..3], [2, 1], "each keeper once");
        let mut made = false;
        world.step_with(&mut |world| {
            if made {
                return;
            }
            made = true;
            let id = world.spawn(1, 1, 5.5, 9.5, None).unwrap();
            let index = world.index_of(id).unwrap();
            world.units[crate::map::index(index)].hit_points = 0;
            world.kill(index);
        });
        assert!(made, "the players thought");
        assert_eq!(world.keepers()[1..3], [2, 1], "taken off, then added back");
        world.recount_keepers();
        assert_eq!(world.keepers()[1..3], [2, 1], "a fresh count agrees");
    }
}
