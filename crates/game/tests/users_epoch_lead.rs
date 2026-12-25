//! The user's own saved games from the original (`game/saves/original/*.ees`, git-ignored), if
//! present, read for the epochs the computer players reached against the humans'.
//!
//! The civilization manager puts off a computer player's next epoch while the best human's
//! epoch is below its own (`AttemptEpochAdvance` 0046c966 against `HighestEpochOfLivingPlayers`
//! 0046d436, which keeps only players whose slot 29, `IsHuman`, answers true;
//! `notes/computer_players.md` 3.6.1). So a computer player can stand at most one epoch above
//! the best human, and with no human at most at epoch 1 above its start. The test checks that
//! bound in every save, and prints each save's epochs by player kind. The files are named by
//! their index in sorted order only: their names are the user's.

use std::{fs, path::PathBuf};

use scenario::{ChunkKind, players::PlayerKind};

fn saves() -> Vec<PathBuf> {
    let folder = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../game/saves/original");
    let mut paths: Vec<PathBuf> = fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|e| e == "ees"))
        .collect();
    paths.sort();
    paths
}

/// The players chunk of a save, exploded.
fn players_chunk(bytes: &[u8]) -> Vec<u8> {
    let parsed = scenario::Scenario::parse(bytes).unwrap();
    for chunk in parsed.chunks() {
        let chunk = chunk.unwrap();
        if chunk.kind != ChunkKind::Players {
            continue;
        }
        let mut body = vec![0u8; chunk.unpacked_bytes().min(1 << 26) as usize];
        let length = chunk.read_into(&mut body).unwrap();
        body.truncate(length as usize);
        return body;
    }
    panic!("a save without a players chunk");
}

#[test]
fn no_computer_player_leads_the_best_human_by_more_than_an_epoch() {
    let paths = saves();
    if paths.is_empty() {
        eprintln!("no game/saves/original; skipping");
        return;
    }
    let mut checked = 0u32;
    for (index, path) in paths.iter().enumerate() {
        let body = players_chunk(&fs::read(path).unwrap());
        // Each player's kind, epoch and starting epoch, the world (index 0) left out.
        let mut players: Vec<(PlayerKind, u32, u32)> = Vec::new();
        scenario::players::read(
            &body,
            &mut |player| {
                if player.index == 0 {
                    return;
                }
                if let (Some(epoch), Some(start)) = (player.epoch, player.starting_epoch) {
                    players.push((player.kind, epoch, start));
                }
            },
            &mut |_| {},
        )
        .unwrap();
        let human_best = players
            .iter()
            .filter(|(kind, _, _)| *kind == PlayerKind::Normal)
            .map(|(_, epoch, _)| *epoch)
            .max();
        let computers: Vec<(u32, u32)> = players
            .iter()
            .filter(|(kind, _, _)| *kind == PlayerKind::Computer)
            .map(|(_, epoch, start)| (*epoch, *start))
            .collect();
        eprintln!(
            "save {index}: best human {human_best:?}, computers (epoch, start) {computers:?}"
        );
        for (epoch, start) in computers {
            // A computer's epoch above the best human's plus one would need an advance the
            // put-off forbids; one standing there from the start is not an advance.
            let bound = human_best.unwrap_or(0).saturating_add(1).max(start);
            assert!(epoch <= bound, "save {index}: a computer at {epoch} past {bound}");
            checked += 1;
        }
    }
    eprintln!("{checked} computer players checked");
}
