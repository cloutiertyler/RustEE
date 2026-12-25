//! A computer player beside the one a game of the original's saved at the same tick
//! (`cargo capture replay --save`): what a load would take from the file (`computer::loaded`)
//! against what the port's own player holds, field by field. The checksum covers units and
//! players; this shows whether the computer players' own clocks, plans and wishes agree too.
//! Nothing in the simulation reads it.

use super::loaded::Loaded;
use crate::world::World;

impl World<'_> {
    /// Tells `differ` each field in which `player`'s computer player differs from the record
    /// `saved`, by its name, its place in a list (a sub-group's by its id, 0 elsewhere), the
    /// file's value and the port's. Returns whether there is one to
    /// compare: the computer players have stepped and `player` is one.
    pub fn beside_saved_computer(
        &self,
        player: u8,
        saved: &scenario::computer_fields::Computer<'_>,
        differ: &mut dyn FnMut(&str, u32, i64, i64),
    ) -> bool {
        let slot = usize::from(player);
        assert!(slot < crate::world::PLAYER_COUNT_MAX, "a player slot");
        let Some(port) = self.computer_state.players[slot] else { return false };
        let mut file = port;
        Loaded::from_saved(saved, self.now_milliseconds(), self).apply(&mut file);
        // The save itself sets both marks, whatever they were (`EEComputerPlayer::Save` 0043ded9,
        // `EECPCivilizationManager::Save_0046dc72`; [`super::Computer::saved`]).
        (file.replan, file.counted) = (port.replan, port.counted);
        let mut fields = 0u32;
        let mut compare = |name: &str, file: i64, port: i64| {
            fields += 1;
            if file != port {
                differ(name, 0, file, port);
            }
        };
        let flag = i64::from;
        for (name, file, port) in [
            ("thought", file.thought, port.thought),
            ("attacked once", file.attacked_once, port.attacked_once),
            ("building hit", file.hit_building, port.hit_building),
            ("citizen hit", file.hit_citizen, port.hit_citizen),
            ("updated", file.updated, port.updated),
            ("waiting", file.waiting, port.waiting),
            ("advancing", file.advancing, port.advancing),
            ("retime", file.retime, port.retime),
        ] {
            compare(name, flag(file), flag(port));
        }
        let held = |id: Option<u32>| id.unwrap_or(u32::MAX);
        for (name, file, port) in [
            ("activities", u32::from(file.activities), u32::from(port.activities)),
            ("plan time", file.plan_ms, port.plan_ms),
            ("attack time", file.attack_ms, port.attack_ms),
            ("island time", file.island_ms, port.island_ms),
            ("epoch time", file.epoch_ms, port.epoch_ms),
            ("counts time", file.counts_ms, port.counts_ms),
            ("houses time", file.houses_ms, port.houses_ms),
            ("build time", file.build_ms, port.build_ms),
            ("defense look", file.defense_ms, port.defense_ms),
            ("replenish time", file.replenish_ms, port.replenish_ms),
            ("ships time", file.ships_ms, port.ships_ms),
            ("town time", file.upgrades.town_ms, port.upgrades.town_ms),
            ("capitol time", file.upgrades.capitol_ms, port.upgrades.capitol_ms),
            ("town held", held(file.upgrades.town), held(port.upgrades.town)),
            ("capitol held", held(file.upgrades.capitol), held(port.upgrades.capitol)),
            ("requests", u32::from(file.request_count), u32::from(port.request_count)),
        ] {
            compare(name, i64::from(file), i64::from(port));
        }
        for (file, port) in file.targets.iter().zip(&port.targets) {
            compare("gatherers wanted", i64::from(*file), i64::from(*port));
        }
        for (file, port) in file.demand.iter().zip(&port.demand) {
            compare("demand", i64::from(*file), i64::from(*port));
        }
        assert!(fields > 0, "something compared");
        self.beside_requests((&file, &port), differ);
        self.beside_lists(player, saved, differ);
        self.beside_combat(player, &saved.combat, differ);
        self.beside_groups(player, &saved.combat, differ);
        assert!(port.player == player, "its own state");
        true
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Attribute, Computers, Difficulty, Roster};
    use scenario::computer_fields::Computer as Saved;
    use scenario::persist::Field as _;

    /// A record that says what the player holds differs in nothing; a timer of its own and one
    /// saved less the clock are each told by name with both values; a person has none.
    #[test]
    fn a_record_is_compared_field_by_field() {
        let mut fixture = crate::world::tests::Fixture::new();
        let mut world = fixture.world(3);
        let attributes = [Attribute::default(); super::super::ATTRIBUTE_COUNT];
        let roster =
            Roster { citizen: 2, town_center: 4, house: None, barracks: None, soldiers: [None; 4] };
        let computers = Computers::new(&world, 1 << 1, &attributes, roster, Difficulty::Medium);
        let now = world.now_milliseconds();
        let mut saved = Saved::blank();
        // As the original's constructors leave them: research not yet built (`+0x114` -1) and
        // the sub-group counter at 1 (0046f0e7).
        (saved.civilization.signed_c, saved.combat.words[1]) = (-1, 1);
        let mut player = computers.computer(&world, 1);
        super::Loaded::from_saved(&saved, now, &world).apply(&mut player);
        computers.put(&mut world, player);
        let told = |saved: &Saved<'_>, of: u8| {
            let mut told = std::vec::Vec::new();
            let compared = world.beside_saved_computer(of, saved, &mut |name, _, file, port| {
                told.push((std::string::String::from(name), file, port));
            });
            compared.then_some(told)
        };
        assert_eq!(told(&saved, 1), Some(std::vec![]), "the same");
        assert_eq!(told(&saved, 2), None, "a person");
        saved.combat.aid_word = 122_050;
        saved.word_ed8 = 5000;
        let attack = i64::from(now) + 5000;
        let expected = [("attack time", attack, i64::from(now)), ("defense look", 122_050, 0)];
        let expected = expected.map(|(name, file, port)| (name.into(), file, port));
        assert_eq!(told(&saved, 1).as_deref(), Some(&expected[..]), "by name");
    }
    extern crate std;
}
