//! A world's changing state as text, a field to a line, for comparing two worlds that should be
//! the same (a saved game and the same game written again, `notes/saved-games-format.md` 12) and
//! saying where they part. The rules, the map and the indexes made again from the units are left
//! out; what a unit keeps in a pool beside it is written with it.

use crate::world::World;
use core::fmt::{Result, Write};

/// Writes `$name` of `$world` for each name given.
macro_rules! fields {
    ($out:expr, $world:expr, $($name:ident),+ $(,)?) => {
        $(writeln!($out, "{}: {:#?}", stringify!($name), $world.$name)?;)+
    };
}

impl World<'_> {
    /// Writes the state into `out`: each of the world's own fields as `name: value`, then each
    /// unit as `unit ID: value` in the order the world holds them.
    pub fn write_state(&self, out: &mut dyn Write) -> Result {
        assert!(self.units().len() <= crate::map::index(self.unit_count), "the units held");
        fields!(out, self, clock, area_beat, random, players, serials, environment, herds, patrols);
        fields!(out, self, conquest, wonders_needed, population_limit, population_bonus);
        fields!(out, self, disabled, obsolete, opened, shut, ai_toggles, population_target);
        fields!(out, self, ai_variables, scenario_orders, combat, aid, research, centers, walls);
        fields!(out, self, computer_state, civilization_points, civilizations, variables, options);
        fields!(out, self, handicap_level, players_in_use, computer_kinds, seated, gather_factor);
        fields!(out, self, variant, starting_epochs, highest_epochs, events, elevation_bonus, wars);
        fields!(out, self, over, teams, civilization_timer, wonder_powers, intelligence, records);
        fields!(out, self, gatherers, keep_alive, population_apart);
        fields!(out, self, left_before_load);
        self.write_groups(out)?;
        for shot in &self.shots[..self.shot_count] {
            writeln!(out, "shot {:08x}: {shot:#?}", shot.id)?;
        }
        for remains in self.remains() {
            writeln!(out, "remains {:08x}: {remains:#?}", remains.id)?;
        }
        for calamity in &self.calamities[..self.calamity_count] {
            writeln!(out, "calamity: {calamity:#?}")?;
        }
        for unit in self.units() {
            writeln!(out, "unit {:08x}: {unit:#?}", unit.id)?;
            writeln!(out, "queued {:08x}: {:#?}", unit.id, self.goals_queued(unit))?;
            let beyond = self.path_beyond(unit);
            writeln!(out, "beyond {:08x}: {beyond:#?}", unit.id)?;
        }
        assert!(self.shot_count <= self.shots.len(), "a bounded sky");
        Ok(())
    }

    /// The computer players' attack groups: each group, then each sub-group by its id, wherever
    /// the pools hold it.
    fn write_groups(&self, out: &mut dyn Write) -> Result {
        for player in 1..self.player_count() {
            for (at, group) in self.groups.of(player).iter().enumerate() {
                if group.mission.is_some() {
                    writeln!(out, "group {player}.{at}: {:?} {:?}", group.mission, group.point)?;
                }
            }
            for ((group, place), view) in self.groups.views(player) {
                let key = view.id;
                writeln!(out, "sub {player}.{key}: {:#?}", *view)?;
                writeln!(out, "at {player}.{key}: {group} {place}")?;
                writeln!(out, "members {player}.{key}: {:#?}", view.members)?;
                writeln!(out, "slots {player}.{key}: {:#?}", view.slots)?;
            }
        }
        assert!(self.player_count() >= 1, "the world at least");
        assert!(usize::from(self.player_count()) <= crate::world::PLAYER_COUNT_MAX, "bounded");
        Ok(())
    }
}
