//! A random-map game an original host starts, as each of its peers builds it: the agreed game
//! (`game::agreed::Agreed`) from the game options (0xa9), the lobby blocks (0x5b) and the
//! start's seed (0x5d) (`notes/random_maps.md` 2, `notes/neoee_join.md` 6).
//!
//! - **The script** is the options' map name (`settings+0x3a8`), matched to the generators
//!   without case; a trailing `.rmv` is dropped here.
//! - **The options** go over word for word: `game::agreed::Terms` puts each in its range as
//!   `EEGameOptions::AssignChecked_00524b8f` does, draws a random starting epoch (14) and looks up
//!   the presets.
//! - **The players** are the blocks a person or a computer plays (kinds 0, 1 and 2), each the
//!   next world player in block order from 1: `CreateGame` (0052599b) walks the 16 blocks in
//!   order and makes an `EEComputerPlayer` for kind 0 and an `EEHumanPlayer` for 1 and 2, each
//!   with the next number (`param_3`, from 1), stored in the player table at that number
//!   ([`world_player`]).
//! - **The seed**: `EEMStartLoading::Execute` (004bee57) copies the 0x5d's seed into both the
//!   synchronized generator and the map seed, so every peer generates the same map.
//!
//! Civilizations are not the room's: nobody has one until a purchase in play (0x7e).

use crate::original_lobby::{GAME_RANDOM_MAP, GameOptions, PlayerInformation};
use game::agreed::Agreed;
use game::create_game::{BLOCKS, Block, COLOURS};

/// What a lobby's block is when it was not sent.
pub const NOT_SENT: Block = Block::OPEN;

/// A lobby block as CreateGame reads it. `local` marks the person at this machine, which only
/// the camera reads.
pub fn block(sent: &PlayerInformation<'_>) -> Block {
    // Kinds past 2 seat nobody; each is kept as it is, 3 open and the rest closed.
    let kind = u8::try_from(sent.kind).unwrap_or(u8::MAX);
    let colour = u8::try_from(sent.colour % u32::from(COLOURS)).expect("below sixteen");
    let team = u8::try_from(sent.team).unwrap_or(0);
    let made = Block { kind, colour, team, citizens: sent.citizens, local: sent.local != 0 };
    assert!(made.colour < COLOURS, "a colour of the table");
    assert_eq!(u32::from(made.kind), sent.kind.min(255), "the kind as sent");
    made
}

/// The name of a map's script as the options carry it, without a trailing `.rmv`.
pub fn script_of(map: &[u8]) -> &[u8] {
    let script = match map.len().checked_sub(4) {
        Some(at) if map[at..].eq_ignore_ascii_case(b".rmv") => &map[..at],
        _ => map,
    };
    assert!(script.len() <= map.len(), "a part of it");
    assert!(map.starts_with(script), "its front");
    script
}

/// The random-map game of the options, the sixteen blocks and the 0x5d's seed; `None` when the
/// options play a file.
pub fn agreed<'a>(
    options: &GameOptions<'a>,
    blocks: &[Block; BLOCKS],
    seed: u32,
) -> Option<Agreed<'a>> {
    if options.game_type != GAME_RANDOM_MAP {
        return None;
    }
    let game = Agreed {
        map: script_of(options.map),
        seed,
        blocks: *blocks,
        speed: options.speed,
        map_size: options.map_size,
        starting_epoch: options.starting_epoch,
        ending_epoch: options.ending_epoch,
        variant: options.variant,
        resources: options.resources,
        population_limit: options.unit_limit,
        wonders: options.wonders,
        difficulty: options.difficulty,
        victory: options.victory != 0,
        lock_teams: options.lock_teams != 0,
        reveal_map: options.reveal != 0,
        cheat_codes: options.cheats != 0,
        custom_civilizations: options.custom_civilizations != 0,
    };
    assert_eq!(game.seed, seed, "the host's");
    assert!(game.map.len() <= options.map.len(), "its script");
    Some(game)
}

/// The world player block `index` plays: one past the seated blocks before it; `None` for a
/// block nobody sits in.
pub fn world_player(blocks: &[Block; BLOCKS], index: u8) -> Option<u8> {
    let own = blocks.get(usize::from(index)).filter(|b| b.seated())?;
    let before = blocks[..usize::from(index)].iter().filter(|b| b.seated()).count();
    let player = u8::try_from(before + 1).expect("sixteen at most");
    assert!(own.seated(), "somebody sits there");
    assert!(player >= 1 && usize::from(player) <= BLOCKS, "a world player past nature");
    Some(player)
}

/// The world players people sit in, observers among them, a bit each.
pub fn people(blocks: &[Block; BLOCKS]) -> u32 {
    let mut mask = 0u32;
    for (index, block) in (0u8..).zip(blocks) {
        if block.kind != game::create_game::COMPUTER
            && let Some(player) = world_player(blocks, index)
        {
            mask |= 1 << player;
        }
    }
    assert_eq!(mask & 1, 0, "the world is nobody's");
    assert!(mask.count_ones() as usize <= BLOCKS, "a person a block at most");
    mask
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::original_lobby::{
        BLOCK_CLOSED, BLOCK_COMPUTER, BLOCK_HUMAN, BLOCK_OBSERVER, BLOCK_OPEN, GAME_SCENARIO,
    };

    const OPTIONS: GameOptions<'static> = GameOptions {
        custom_civilizations: 1,
        unapplied: 0,
        cheats: 0,
        difficulty: 2,
        ending_epoch: 9,
        speed: 3,
        game_type: GAME_RANDOM_MAP,
        variant: 2,
        lock_speed: 0,
        lock_teams: 1,
        map_size: 2,
        record: 0,
        resources: 4,
        reveal: 1,
        starting_epoch: 14,
        unit_limit: 300,
        victory: 1,
        wonders: 5,
        map: b"Continental.rmv",
    };

    fn sent(index: u32, kind: u32, team: u32) -> PlayerInformation<'static> {
        PlayerInformation {
            index,
            kind,
            saved_kind: 3,
            name: b"",
            unread: 0,
            colour: 16 + index,
            team,
            citizens: 5 + index,
            ready: 0,
            local: u8::from(index == 3),
            last: 1,
        }
    }

    /// A host, an open block, a computer, an observer and a closed block: three world players in
    /// block order, with their teams and citizens, and colours held to the table.
    #[test]
    fn blocks_become_world_players_in_order() {
        let kinds = [BLOCK_HUMAN, BLOCK_OPEN, BLOCK_COMPUTER, BLOCK_OBSERVER, BLOCK_CLOSED];
        let mut blocks = [NOT_SENT; BLOCKS];
        for ((at, kind), made) in (0u32..).zip(kinds).zip(&mut blocks) {
            *made = block(&sent(at, kind, at));
        }
        let seats: [Option<u8>; 6] =
            core::array::from_fn(|at| world_player(&blocks, u8::try_from(at).unwrap()));
        assert_eq!(seats, [Some(1), None, Some(2), Some(3), None, None]);
        let computer = blocks[2];
        assert_eq!((computer.team, computer.citizens, computer.colour), (2, 7, 2));
        assert!(blocks[3].local && !blocks[0].local);
        assert_eq!(world_player(&blocks, 200), None, "no such block");
        assert_eq!(people(&blocks), 0b1010, "the host and the observer");
    }

    /// Every option the room sends is in the agreed game, as sent: the script without its
    /// extension, a random epoch left for the terms to draw; a scenario's options are no random
    /// map.
    #[test]
    fn every_option_is_kept() {
        let blocks = [NOT_SENT; BLOCKS];
        let game = agreed(&OPTIONS, &blocks, 12345).unwrap();
        assert_eq!((game.map, game.seed), (&b"Continental"[..], 12345));
        assert_eq!((game.speed, game.map_size, game.variant, game.resources), (3, 2, 2, 4));
        assert_eq!((game.starting_epoch, game.ending_epoch), (14, 9));
        assert_eq!((game.population_limit, game.wonders, game.difficulty), (300, 5, 2));
        assert!(game.victory && game.lock_teams && game.reveal_map && game.custom_civilizations);
        assert!(!game.cheat_codes);
        assert_eq!(script_of(b"Plains"), b"Plains");
        assert_eq!(script_of(b"a.RMV"), b"a");
        let file = GameOptions { game_type: GAME_SCENARIO, ..OPTIONS };
        assert_eq!(agreed(&file, &blocks, 1), None);
    }
}
