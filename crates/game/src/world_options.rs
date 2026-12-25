//! The world's game flags and town counter that a saved game's world chunk carries
//! (`notes/saved-games-format.md` 2): what `EEPWorldHelper`'s saving constructor (0053fc80)
//! takes from the world and `CopyToGameState` (0053fe1f) gives back to the game-state record,
//! from which `EEWorld::SetUpGame` (0052e7c8) sets the world **[sure for the copies]**.
//!
//! | World | Helper | Record | Set up from |
//! | --- | --- | --- | --- |
//! | `+0xb9b` unit improvements | `+0x38` | `+0x4ff` | `+0x4ff` |
//! | `+0xb9f` teams locked | `+0x39` | `+0x4fe` | `+0x409` (the options' `+0x401`) |
//! | `+0xb9a` cheat codes allowed | `+0x3a` | `+0x40c` | `+0x40c` (the options' `+0x404`) |
//! | `+0xb6c` last town id | `+0x30` | `+0x4f4` | `+0x4f4` |
//!
//! The world's reset starts them at 1, 1, 0 and 0 (`FUN_0052ccc9`: `+0xb9b` and `+0xb9a` set,
//! `+0xb9f` and `+0xb6c` cleared).
//!
//! `+0xb9f` is set up from the game options (the record holds them 8 bytes in, so its `+0x409`
//! is the options' `+0x401`, as `+0x408` is victory), not from the record word the
//! chunk fills (`+0x4fe`, which nothing reads); and cheat codes come from the options' `+0x404`
//! too. The chunk's bytes are those options as the saving game set them: in all 37 campaigns
//! and the user's 52 saved games each equals the header's (`flags[1]`, `flags[4]`;
//! `scenario`'s `the_world_chunks_flags_agree_with_the_header`), and the port
//! takes Lock Teams from the header (`world_builder::scenario_game`), as the set-up does.
//!
//! What reads them: unit improvements gate the per-unit upgrades panel (`FUN_00640476`,
//! `FUN_0064050d`, `FUN_006405bd`, text 0x7546) and a computer player's improvement purchases
//! (`FUN_00456077`); cheat codes are tested by the chat (`FUN_00520339`, `FUN_005c28d6`); the
//! town counter numbers each new `EETown` (`FUN_00554f11`: `++DAT_00918e6c`). A load sets the
//! counter before the players are made (`SetUpGame` copies `+0x4f4` to `+0xb6c` before
//! `CreatePlayers_0052f327`), so the towns it rebuilds take the ids after the file's and leave the counter past them
//! (`original::load_file`). Those readers are ported: the panel and its help, the improvements
//! (`crate::computer::improvements`) and the chat's codes (`crate::cheats`); Lock Teams is read by
//! the diplomacy screen, and the scenario editor writes all three.

/// The flags and the counter, as the world holds them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WorldOptions {
    /// `+0xb9b`: unit improvements allowed.
    pub unit_improvements: u8,
    /// `+0xb9f`: the options' `+0x401`, teams locked (the registry's `Lock Teams`; Record Game is
    /// the options' `+0x405`, `notes/recorded_games.md` 2).
    pub teams_locked: u8,
    /// `+0xb9a`: cheat codes allowed.
    pub cheats_allowed: u8,
    /// `+0xb6c`: the last town id given.
    pub town_counter: u32,
}

impl WorldOptions {
    /// As the world's constructor leaves them.
    pub const START: WorldOptions =
        WorldOptions { unit_improvements: 1, teams_locked: 0, cheats_allowed: 1, town_counter: 0 };

    /// The save's bytes: the three flags, then the counter.
    pub fn bytes(&self) -> [u8; 7] {
        let counter = self.town_counter.to_le_bytes();
        let bytes = [
            self.unit_improvements,
            self.teams_locked,
            self.cheats_allowed,
            counter[0],
            counter[1],
            counter[2],
            counter[3],
        ];
        assert_eq!(Self::from_bytes(bytes), *self, "reads back");
        bytes
    }

    /// The options from [`WorldOptions::bytes`].
    pub fn from_bytes(bytes: [u8; 7]) -> WorldOptions {
        let town_counter = u32::from_le_bytes([bytes[3], bytes[4], bytes[5], bytes[6]]);
        let options = WorldOptions {
            unit_improvements: bytes[0],
            teams_locked: bytes[1],
            cheats_allowed: bytes[2],
            town_counter,
        };
        assert_eq!(options.town_counter.to_le_bytes(), bytes[3..], "the counter's bytes");
        options
    }
}

impl crate::world::World<'_> {
    /// The world's flags and town counter.
    pub fn options(&self) -> WorldOptions {
        self.options
    }

    /// Sets them, as `EEWorld::SetUpGame` (0052e7c8) does from the game-state record.
    pub fn set_options(&mut self, options: WorldOptions) {
        self.options = options;
        assert_eq!(self.options, options, "as given");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The reset's values (`FUN_0052ccc9`: `+0xb9b` and `+0xb9a` 1, `+0xb9f` and the counter 0)
    /// and the save's seven bytes, which read back.
    #[test]
    fn options_start_as_the_world_does_and_read_back() {
        let start = WorldOptions::START;
        assert_eq!((start.unit_improvements, start.cheats_allowed), (1, 1));
        assert_eq!((start.teams_locked, start.town_counter), (0, 0));
        let options = WorldOptions { town_counter: 0x0102_0304, ..start };
        assert_eq!(options.bytes(), [1, 0, 1, 4, 3, 2, 1]);
        assert_eq!(WorldOptions::from_bytes(options.bytes()), options);
    }

    /// Any seven bytes are a record: the flags are kept as they come, not turned into
    /// booleans, the counter is the last four bytes little-endian, and writing reads back
    /// byte for byte. A world holds what it is given and starts as the reset leaves it.
    #[test]
    fn any_seven_bytes_read_back_unchanged() {
        let mut rng = crate::seeded::Seeded::new(5);
        for _ in 0..300 {
            let mut bytes = [0u8; 7];
            for byte in &mut bytes {
                *byte = u8::try_from(rng.below(256)).unwrap();
            }
            let options = WorldOptions::from_bytes(bytes);
            assert_eq!(options.bytes(), bytes, "byte for byte");
            assert_eq!(
                [options.unit_improvements, options.teams_locked, options.cheats_allowed],
                bytes[..3],
                "the flags as they come"
            );
            assert_eq!(options.town_counter, u32::from_le_bytes(bytes[3..].try_into().unwrap()));
        }
        let max = WorldOptions { town_counter: u32::MAX, ..WorldOptions::START };
        assert_eq!(max.bytes()[3..], [255; 4]);
        let mut fixture = crate::world::tests::Fixture::new();
        let mut world = fixture.world(1);
        assert_eq!(world.options(), WorldOptions::START, "a new world's");
        world.set_options(max);
        assert_eq!(world.options(), max);
    }
}
