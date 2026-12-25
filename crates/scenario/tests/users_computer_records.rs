//! The computer players' records in the user's own saved games from the original
//! (`game/saves/original/*.ees`, git-ignored, named by index only), read as
//! `game::computer::loaded` takes them: each field the load gives the port is checked against
//! what the original's code says it holds, so a field read from the wrong place shows.
//!
//! - The research manager's epoch (`+0x114`) is the one it last rebuilt its candidates for,
//!   which its update keeps at the player's epoch (`Update` 00486a74): -1 or at most the
//!   player's current epoch.
//! - The AI toggles (the tuning block's nine bytes) and the flags are bytes of 0 or 1.
//! - The epoch timer (`+0x58`, saved less the clock) is within a day of the clock, or the
//!   "no epoch" mark above 4,000,000,000 less the clock.
//! - The build queues' entries are a class of the tree and a tile; the unit requests' counts
//!   are under 300 or dropped by the load.
//! - The wall manager's pairs name a player; the resource centers' sites are world objects.

use std::{fs, path::PathBuf};

use scenario::ChunkKind;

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

/// A chunk's body, exploded.
fn chunk(bytes: &[u8], kind: ChunkKind) -> Option<(Vec<u8>, (u32, u32))> {
    let parsed = scenario::Scenario::parse(bytes).ok()?;
    for found in parsed.chunks() {
        let found = found.ok()?;
        if found.kind == kind {
            let mut body = vec![0u8; found.unpacked_bytes().min(1 << 26) as usize];
            let length = found.read_into(&mut body).ok()?;
            body.truncate(length as usize);
            return Some((body, (found.major, found.minor)));
        }
    }
    None
}

/// A day in milliseconds: no timer a game sets lies further ahead.
const DAY_MS: u32 = 24 * 60 * 60 * 1000;

/// The longest of each list the port bounds (`game::computer::groups`): a sub-group's members,
/// a group's sub-groups, and a player's groups, sub-groups, members, requests and their slots.
#[derive(Debug, Default)]
#[allow(dead_code, reason = "printed")]
struct Most {
    members: u32,
    group_subs: u32,
    player_groups: u32,
    player_subs: u32,
    player_members: u32,
    player_requests: u32,
    player_slots: u32,
}

#[test]
fn computer_records_hold_what_the_load_takes() {
    let paths = saves();
    if paths.is_empty() {
        eprintln!("no game/saves/original; skipping");
        return;
    }
    let (mut computers, mut requests, mut buildings, mut walls, mut centers) = (0, 0, 0, 0, 0);
    let (mut sub_kinds, mut most_per_group) = ([0u32; 9], [0u32; 9]);
    let (mut states, mut slots) = (Vec::new(), Vec::new());
    // The most a sub-group, a group and a player hold of each list the port bounds.
    let mut most = Most::default();
    for (index, path) in paths.iter().enumerate() {
        let bytes = fs::read(path).unwrap();
        let (players, _) = chunk(&bytes, ChunkKind::Players).unwrap();
        let mut epochs = [0u32; 32];
        let read = scenario::players::read(
            &players,
            &mut |p| {
                if let Some(slot) = epochs.get_mut(usize::try_from(p.index).unwrap_or(usize::MAX)) {
                    *slot = p.epoch.unwrap_or(0);
                }
            },
            &mut |_| {},
        );
        read.unwrap();
        let fields = scenario::players_fields::read(&players).unwrap();
        for (slot, player) in fields.players.iter().enumerate() {
            let Some(computer) = player.computer else { continue };
            computers += 1;
            let at = format!("save {index} player {slot}");
            let civilization = computer.civilization;
            let epoch = epochs[slot];
            assert!(
                civilization.signed_c == -1
                    || (0..=i32::try_from(epoch).unwrap()).contains(&civilization.signed_c),
                "{at}: research built for {} in epoch {epoch}",
                civilization.signed_c
            );
            let flags = computer.tuning.flags.iter().chain(&computer.flags);
            assert!(flags.copied().all(|b| b <= 1), "{at}: flag bytes");
            let ahead = i32::from_ne_bytes(civilization.word_e.to_ne_bytes()).unsigned_abs();
            assert!(
                ahead < DAY_MS || civilization.word_e > 0xee6b_2800,
                "{at}: epoch timer {:#x}",
                civilization.word_e
            );
            for queue in &civilization.places {
                for entry in queue.iter() {
                    let ([class, x], y) = (entry.tile, entry.word);
                    assert!((0..0x400).contains(&class), "{at}: a class, {class}");
                    assert!((0..512).contains(&x) && (0..512).contains(&y), "{at}: a tile");
                    buildings += 1;
                }
            }
            for list in &civilization.classes {
                requests += list.count();
            }
            for [_, enemy] in civilization.pairs_g.iter() {
                assert!(enemy < 16, "{at}: a player, {enemy}");
                walls += 1;
            }
            let (mut groups, mut subs, mut members) = (0, 0, 0);
            for group in computer.combat.groups.iter() {
                let mut kinds = [0u32; 9];
                groups += 1;
                for sub in group.subgroups.iter() {
                    subs += 1;
                    let held = u32::try_from(sub.common.members.iter().count()).unwrap();
                    members += held;
                    most.members = most.members.max(held);
                    let kind = usize::try_from(sub.kind).unwrap_or(8).min(8);
                    kinds[kind] += 1;
                    sub_kinds[kind] += 1;
                    states.push(sub.common.word_b);
                }
                for (most, count) in most_per_group.iter_mut().zip(kinds) {
                    *most = (*most).max(count);
                }
                most.group_subs = most.group_subs.max(kinds.iter().sum());
            }
            let (mut requests, mut asked) = (0, 0);
            for request in computer.combat.requests.iter() {
                slots.push(request.items.count());
                requests += 1;
                asked += request.items.count();
            }
            most.player_groups = most.player_groups.max(groups);
            most.player_subs = most.player_subs.max(subs);
            most.player_members = most.player_members.max(members);
            most.player_requests = most.player_requests.max(requests);
            most.player_slots = most.player_slots.max(asked);
            for center in computer.groups.iter() {
                assert!(center.units.iter().all(|id| id >> 24 == 0), "{at}: world objects");
                assert!(center.flag <= 1, "{at}: an enabled byte");
                centers += 1;
            }
        }
    }
    eprintln!(
        "{computers} computer players: {buildings} queued buildings, {requests} unit requests, \
         {walls} wall pairs, {centers} resource centers"
    );
    states.sort_unstable();
    states.dedup();
    slots.sort_unstable();
    eprintln!(
        "sub-groups by kind {sub_kinds:?}, the most of a kind in one group {most_per_group:?}"
    );
    eprintln!("the most of each list: {most:?}");
    eprintln!("their states {states:?}; request slots, sorted {slots:?}");
    assert!(computers > 0, "the user's saves hold computer players");
}
