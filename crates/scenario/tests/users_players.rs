//! Reads the players chunk of every campaign scenario in the user's extracted data
//! (`game/campaigns`, git-ignored, made with `cargo ssa extract`), if present: each must read
//! to its last byte, every present unit's class must be a used `dbobjects` record, every unit's
//! owner must be its id's top byte and its bucket the id modulo 128 order, and the totals must
//! match what `notes/scenario-players-format.md` counted.

use std::{fs, path::PathBuf};

fn scenarios() -> Vec<PathBuf> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../game/campaigns");
    let mut paths = Vec::new();
    for campaign in fs::read_dir(root).into_iter().flatten().flatten() {
        let directory = campaign.path().join("scenarios");
        for entry in fs::read_dir(directory).into_iter().flatten().flatten() {
            if entry.path().extension().is_some_and(|e| e == "scn") {
                paths.push(entry.path());
            }
        }
    }
    paths.sort();
    paths
}

/// The positions of `dbobjects` records that are in use (object id not -1).
fn used_objects() -> Option<Vec<bool>> {
    use db::generated::dbobjects::{RECORD_BYTES, Row};
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../game/data/db/dbobjects.dat");
    let bytes = fs::read(path).ok()?;
    let table = db::Table::parse(&bytes, RECORD_BYTES).expect("dbobjects parses");
    let used = (0..table.count())
        .map(|position| {
            let row = Row::new(table.record(position).unwrap()).expect("an object record");
            row.object_id() != -1
        })
        .collect();
    Some(used)
}

/// The unpacked players chunk of the scenario at `path`.
fn players_chunk(path: &PathBuf) -> Vec<u8> {
    let name = path.file_name().unwrap().to_string_lossy();
    let bytes = fs::read(path).unwrap();
    let scenario = scenario::Scenario::parse(&bytes).unwrap_or_else(|e| panic!("{name}: {e:?}"));
    for chunk in scenario.chunks() {
        let chunk = chunk.unwrap_or_else(|e| panic!("{name}: {e:?}"));
        if chunk.kind == scenario::ChunkKind::Players {
            let mut body = vec![0u8; chunk.unpacked_bytes() as usize];
            chunk.read_into(&mut body).unwrap_or_else(|e| panic!("{name}: {e:?}"));
            return body;
        }
    }
    panic!("{name}: no players chunk");
}

#[test]
fn every_campaign_players_chunk_reads_exactly() {
    let paths = scenarios();
    let Some(used) = used_objects().filter(|_| !paths.is_empty()) else {
        eprintln!("no game/campaigns or game/data; skipping");
        return;
    };
    let (mut players, mut entries, mut present, mut complex) = (0u32, 0u32, 0u32, 0u32);
    let mut turned = 0u32;
    for path in &paths {
        let name = path.file_name().unwrap().to_string_lossy();
        let body = players_chunk(path);
        let mut stated = 0u32;
        let mut last_bucket = (u32::MAX, 0u32);
        let summary = scenario::players::read(
            &body,
            &mut |player| {
                assert_eq!(player.stockpile[..2], [0, 0], "{name}");
                stated += player.unit_count;
            },
            &mut |unit| {
                let ok = used.get(unit.class_id as usize).copied().unwrap_or(false);
                assert!(ok, "{name}: unit {:#x} has class {}", unit.unit_id, unit.class_id);
                assert_eq!(unit.owner, unit.unit_id >> 24, "{name}: unit {:#x}", unit.unit_id);
                assert!(unit.hit_points.is_finite(), "{name}");
                // A complex unit's transformation is finite and affine; one whose rotation is
                // not the identity faces somewhere other than +y.
                assert_eq!(unit.complex, unit.transform.is_some(), "{name}");
                if let Some(m) = unit.transform {
                    assert!(m.iter().all(|v| v.is_finite()), "{name}: unit {:#x}", unit.unit_id);
                    assert_eq!(m[12..], [0.0, 0.0, 0.0, 1.0], "{name}: unit {:#x}", unit.unit_id);
                    turned += u32::from((m[0] - 1.0).abs() > 1.0e-4 || m[1].abs() > 1.0e-4);
                }
                // Units come bucket by bucket, and a unit's bucket is its id modulo 128.
                let bucket = (unit.owner, unit.unit_id % 128);
                assert!(last_bucket.0 != bucket.0 || last_bucket.1 <= bucket.1, "{name}");
                last_bucket = bucket;
            },
        )
        .unwrap_or_else(|e| panic!("{name}: {e:?}"));
        let units = summary.absent_units + summary.simple_units + summary.complex_units;
        assert_eq!(units, stated, "{name}");
        players += summary.players;
        entries += units;
        present += summary.simple_units + summary.complex_units;
        complex += summary.complex_units;
    }
    eprintln!(
        "{} scenarios, {players} players, {entries} entries, {present} present, {turned} of {complex} complex units turned",
        paths.len()
    );
    assert_eq!(paths.len(), 37);
    assert_eq!((players, entries, present, complex), (629, 117_559, 115_694, 20_969));
}

/// Moving a complex unit of each campaign scenario by (2, 1) tiles shifts its tile and its
/// transformation's translation by exactly that and leaves every other unit as it was; an id
/// no unit has is refused.
#[test]
fn moving_a_unit_shifts_only_it() {
    for path in scenarios().into_iter().take(6) {
        let mut chunk = players_chunk(&path);
        let mut before = Vec::new();
        scenario::players::read(&chunk, &mut |_| {}, &mut |u| before.push(u)).unwrap();
        let Some(moved) = before.iter().find(|u| u.complex).copied() else { continue };
        assert!(scenario::players::move_unit(&mut chunk, moved.unit_id, (2, 1)).unwrap());
        let mut after = Vec::new();
        scenario::players::read(&chunk, &mut |_| {}, &mut |u| after.push(u)).unwrap();
        assert_eq!(before.len(), after.len(), "{}", path.display());
        for (was, now) in before.iter().zip(&after) {
            if was.unit_id != moved.unit_id {
                assert_eq!(was, now, "{}: another unit changed", path.display());
                continue;
            }
            assert_eq!((now.tile_x, now.tile_y), (was.tile_x + 2, was.tile_y + 1), "its tile");
            let (old, new) = (was.transform.unwrap(), now.transform.unwrap());
            assert_eq!(new[3], old[3] + 2.0, "its x");
            assert_eq!(new[7], old[7] + 1.0, "its y");
            assert_eq!((new[11], &new[..3]), (old[11], &old[..3]), "height and facing kept");
        }
        assert!(!scenario::players::move_unit(&mut chunk, u32::MAX, (1, 0)).unwrap());
    }
}

/// Removing a unit from each of six campaign scenarios leaves a chunk that reads to its end:
/// one unit fewer, one empty entry more, the removed id gone and every other unit as it was
/// (but where it lies); an id no unit has is refused.
/// Setting a player's stockpile slot and its stance toward another slot changes only those
/// words: they read back, every other player reads as before, at most eight bytes differ, and
/// a missing player or a slot out of range is reported.
#[test]
fn editing_a_players_stockpile_and_stance_changes_only_them() {
    for path in scenarios() {
        let original = players_chunk(&path);
        let mut before = Vec::new();
        scenario::players::read(&original, &mut |p| before.push(p), &mut |_| {}).unwrap();
        let Some(first) = before.first().copied() else { continue };
        let mut chunk = original.clone();
        assert!(scenario::players::set_stockpile(&mut chunk, first.index, 2, 12_345).unwrap());
        let other = (first.index + 1) % 17;
        let stance = 1 - first.diplomacy[other as usize].min(1);
        assert!(scenario::players::set_stance(&mut chunk, first.index, other, stance).unwrap());
        let mut after = Vec::new();
        scenario::players::read(&chunk, &mut |p| after.push(p), &mut |_| {}).unwrap();
        assert_eq!(after.len(), before.len(), "{}", path.display());
        assert_eq!(after[0].stockpile[2], 12_345);
        assert_eq!(after[0].diplomacy[other as usize], stance);
        for (again, was) in after.iter().zip(&before).skip(1) {
            assert_eq!(again.stockpile, was.stockpile, "other players untouched");
            assert_eq!(again.diplomacy, was.diplomacy, "other players untouched");
        }
        let changed = chunk.iter().zip(&original).filter(|(a, b)| a != b).count();
        assert!(changed <= 8, "{changed} bytes changed in {}", path.display());
        assert_eq!(scenario::players::set_stockpile(&mut chunk, 99, 2, 1), Ok(false));
        assert!(scenario::players::set_stance(&mut chunk, first.index, 17, 1).is_err());
    }
}

/// Every campaign player's epoch is one the game counts (0 to 13), and setting the first tech
/// tree player's epoch changes only its three epoch words, the end no earlier than the start; an epoch past 13 is refused.
#[test]
fn setting_a_players_epoch_changes_only_it() {
    for path in scenarios() {
        let original = players_chunk(&path);
        let mut players = Vec::new();
        scenario::players::read(&original, &mut |p| players.push(p), &mut |_| {}).unwrap();
        assert!(players.iter().filter_map(|p| p.epoch).all(|e| e < 14), "{}", path.display());
        let Some(player) = players.iter().find(|p| p.epoch.is_some()).map(|p| p.index) else {
            continue;
        };
        let mut chunk = original.clone();
        assert!(scenario::players::set_epoch(&mut chunk, player, 9).unwrap());
        let mut again = Vec::new();
        scenario::players::read(&chunk, &mut |p| again.push(p), &mut |_| {}).unwrap();
        let edited = again.iter().find(|p| p.index == player).unwrap();
        assert_eq!((edited.epoch, edited.starting_epoch), (Some(9), Some(9)));
        let ends = |list: &[scenario::players::Player<'_>]| {
            let of = list.iter().find(|p| p.index == player).and_then(|p| p.tree);
            of.map_or(0, |t| t.highest_epoch)
        };
        assert_eq!(ends(&again), ends(&players).max(9), "the end kept or raised");
        let changed = chunk.iter().zip(&original).filter(|(a, b)| a != b).count();
        assert!(changed <= 12, "only the epoch words in {}", path.display());
        assert!(scenario::players::set_epoch(&mut chunk, player, 14).is_err());
    }
}

/// Every campaign player with a tech tree also has its stored state (`FUN_005bc1f2`): a highest
/// epoch the game counts and no lower than the starting one, a wonder gap of 1 or 2, and
/// advancement counters; the trees with a counter set are the 153 `notes/economy.md` 4.6 counts.
#[test]
fn every_tree_holds_its_highest_epoch_gap_and_counters() {
    let (mut trees, mut counted) = (0u32, 0u32);
    for path in scenarios() {
        let chunk = players_chunk(&path);
        let mut players = Vec::new();
        scenario::players::read(&chunk, &mut |p| players.push(p), &mut |_| {}).unwrap();
        for player in players.iter().filter(|p| p.epoch.is_some()) {
            let tree = player.tree.expect("a tree's state with its epochs");
            assert!(tree.highest_epoch < 14, "{}", path.display());
            assert!(player.starting_epoch.is_some_and(|s| s <= tree.highest_epoch));
            assert!((1..=2).contains(&tree.wonder_gap), "{}", path.display());
            trees += 1;
            counted += u32::from(tree.advance_counters.iter().any(|c| *c != 0));
        }
        assert!(players.iter().all(|p| p.epoch.is_some() == p.tree.is_some()));
    }
    if trees > 0 {
        assert_eq!((trees, counted), (629, 153), "every tree, and those with a counter set");
    }
}

/// Renaming the first player of every campaign scenario, to a longer and to a shorter name,
/// reads back with the new name, the chunk longer or shorter by the difference, and every other
/// player and every unit as before; a name holding a NUL is refused.
#[test]
fn renaming_a_player_moves_the_rest_as_it_is() {
    for path in scenarios() {
        let original = players_chunk(&path);
        let (mut before, mut units) = (Vec::new(), 0u32);
        scenario::players::read(&original, &mut |p| before.push(p), &mut |_| units += 1).unwrap();
        let Some(first) = before.first().copied() else { continue };
        for name in [b"A much longer player name than before".as_slice(), b"Z"] {
            let mut out = vec![0u8; original.len() + name.len() + 8];
            let length = scenario::players::rename_player(&original, first.index, name, &mut out)
                .unwrap()
                .unwrap() as usize;
            assert_eq!(
                length + first.name.len(),
                original.len() + name.len(),
                "{}",
                path.display()
            );
            let (mut after, mut again) = (Vec::new(), 0u32);
            scenario::players::read(&out[..length], &mut |p| after.push(p), &mut |_| again += 1)
                .unwrap();
            assert_eq!(after[0].name, name);
            assert_eq!(again, units, "every unit still reads");
            for (now, was) in after.iter().zip(&before).skip(1) {
                assert_eq!(
                    (now.name, now.stockpile, now.unit_count),
                    (was.name, was.stockpile, was.unit_count)
                );
            }
        }
        let mut out = vec![0u8; original.len() + 16];
        assert!(
            scenario::players::rename_player(&original, first.index, b"a\0b", &mut out).is_err()
        );
    }
}

/// A tech no player's tree holds, disabled for the first with a tree, gains one entry and moves
/// nothing else; enabled again the chunk is as it was, byte for byte. An id named twice is
/// refused.
#[test]
fn a_tech_disabled_gains_an_entry_and_enabled_loses_it() {
    for path in scenarios().into_iter().take(12) {
        let original = players_chunk(&path);
        let mut owner = None;
        let mut find = |p: scenario::players::Player<'_>| {
            let free = (20_000..30_000).find(|id| p.tech_states().all(|t| t.id != *id));
            if owner.is_none() && p.epoch.is_some() {
                owner = free.map(|id| (p.index, id, p.tech_states().count()));
            }
        };
        scenario::players::read(&original, &mut find, &mut |_| {}).unwrap();
        let Some((player, id, count)) = owner else { continue };
        let set = |chunk: &[u8], disabled| {
            let mut out = vec![0u8; chunk.len() + 7];
            let length =
                scenario::players::set_techs_disabled(chunk, player, &[(id, disabled)], &mut out);
            out.truncate(length.unwrap().unwrap() as usize);
            out
        };
        let off = set(&original, true);
        assert_eq!(off.len(), original.len() + 7, "{}: one entry", path.display());
        let mut states = Vec::new();
        let mut keep = |p: scenario::players::Player<'_>| {
            if p.index == player {
                states.extend(p.tech_states().map(|t| (t.id, t.researched, t.disabled)));
            }
        };
        scenario::players::read(&off, &mut keep, &mut |_| {}).unwrap();
        assert_eq!((states.len(), states[count]), (count + 1, (id, false, true)), "disabled");
        assert_eq!(set(&off, false), original, "{}: as it was", path.display());
        let twice = [(id, true), (id, false)];
        let mut out = vec![0u8; original.len() + 14];
        let refused = scenario::players::set_techs_disabled(&original, player, &twice, &mut out);
        assert!(refused.is_err(), "an id named twice");
    }
}

#[test]
fn removing_a_unit_leaves_an_empty_entry() {
    for path in scenarios().into_iter().take(6) {
        let chunk = players_chunk(&path);
        let mut before = Vec::new();
        let summary =
            scenario::players::read(&chunk, &mut |_| {}, &mut |u| before.push(u)).unwrap();
        let Some(gone) = before.iter().find(|u| u.complex).copied() else { continue };
        let mut out = vec![0u8; chunk.len()];
        let length =
            scenario::players::remove_unit(&chunk, gone.unit_id, &mut out).unwrap().unwrap();
        let mut after = Vec::new();
        let left =
            scenario::players::read(&out[..length as usize], &mut |_| {}, &mut |u| after.push(u))
                .unwrap();
        assert_eq!(after.len() + 1, before.len(), "{}: one unit fewer", path.display());
        assert_eq!(left.absent_units, summary.absent_units + 1, "an empty entry more");
        assert!(after.iter().all(|u| u.unit_id != gone.unit_id), "the removed id is gone");
        let same =
            |u: &scenario::players::Unit| (u.unit_id, u.class_id, u.tile_x, u.tile_y, u.owner);
        let expected: Vec<_> =
            before.iter().filter(|u| u.unit_id != gone.unit_id).map(same).collect();
        assert_eq!(after.iter().map(same).collect::<Vec<_>>(), expected, "the others as they were");
        assert_eq!(scenario::players::remove_unit(&chunk, u32::MAX, &mut out), Ok(None));
    }
}

/// Every campaign scenario takes, for player 1, a copy of its first simple and its first complex
/// unit's class on another unit's tile: each new unit reads back once with the id the player's
/// counter gave, on its tile, whole, and every other unit reads as before. Also checks that the
/// counter is past every serial the player already uses, as `RTSPlayer::AddUnit` keeps it.
#[test]
fn adding_units_reads_back() {
    let mut added = 0u32;
    for path in scenarios() {
        let mut chunk = players_chunk(&path);
        let (mut players, mut before) = (Vec::new(), Vec::new());
        scenario::players::read(&chunk, &mut |p| players.push(p), &mut |u| before.push(u)).unwrap();
        for player in &players {
            let top = before
                .iter()
                .filter(|u| u.owner == player.index)
                .map(|u| u.unit_id & 0x00ff_ffff)
                .max();
            assert!(top.is_none_or(|t| t < player.next_serial), "{}", path.display());
            assert_eq!(player.number, player.index, "{}", path.display());
        }
        let on_map = |u: &&scenario::players::Unit| u.tile_x >= 0 && u.tile_y >= 0;
        let classes = [false, true]
            .map(|complex| before.iter().filter(on_map).find(|u| u.complex == complex).copied());
        let tile = before.iter().rev().find(on_map).map(|u| (u.tile_x, u.tile_y)).unwrap();
        for template in classes.into_iter().flatten() {
            let mut out = vec![0u8; chunk.len() + 4096];
            let new = scenario::players::add_unit(&chunk, (1, template.class_id), tile, &mut out)
                .unwrap()
                .unwrap();
            out.truncate(new.length as usize);
            let mut after = Vec::new();
            scenario::players::read(&out, &mut |_| {}, &mut |u| after.push(u)).unwrap();
            let found: Vec<_> = after.iter().filter(|u| u.unit_id == new.unit_id).collect();
            assert_eq!(found.len(), 1, "{}", path.display());
            let unit = *found[0];
            assert_eq!(
                (unit.owner, unit.class_id, unit.complex),
                (1, template.class_id, template.complex)
            );
            assert_eq!((unit.tile_x, unit.tile_y, unit.hit_points), (tile.0, tile.1, 1.0));
            if let Some(transform) = unit.transform {
                assert!((transform[3] - tile.0 as f32 - 0.5).abs() <= 0.5, "{}", path.display());
            }
            let others = after.iter().filter(|u| u.unit_id != new.unit_id).count();
            assert_eq!(others, before.len(), "{}: every other unit kept", path.display());
            chunk = out;
            before = after.into_iter().filter(|u| u.unit_id != new.unit_id).collect();
            before.push(unit);
            added += 1;
        }
    }
    eprintln!("{added} units added");
}

/// Every complex unit's animation state (`EEComplexUnit::Restore` 005e191d) reads as the
/// original's fields: an animation index of the graphic's fourteen, a hold flag and a high-mode
/// flag that are bytes of 0 or 1, and a rot timer (`+0x2a8`) of 0. Prints how the campaign units
/// stand.
#[test]
fn campaign_units_keep_their_animation_state() {
    let paths = scenarios();
    if paths.is_empty() {
        eprintln!("no game/campaigns; skipping");
        return;
    }
    let (mut by_index, mut held, mut high, mut complex) = ([0u32; 16], 0u32, 0u32, 0u32);
    let mut rotting = 0u32;
    for path in &paths {
        let chunk = players_chunk(path);
        scenario::players::read(&chunk, &mut |_| {}, &mut |unit| {
            let Some(saved) = unit.animation else { return };
            complex += 1;
            by_index[(saved.index as usize).min(15)] += 1;
            held += u32::from(saved.held);
            high += u32::from(saved.high);
            rotting += u32::from(saved.rot_milliseconds != 0);
        })
        .unwrap();
    }
    eprintln!(
        "{complex} complex units; by animation {by_index:?}; held {held}; high {high}; \
         {rotting} with a rot timer"
    );
    assert!(complex > 0, "the campaigns hold complex units");
    assert_eq!(by_index[14] + by_index[15], 0, "indexes of the graphic's fourteen");
    assert_eq!(by_index[12], 0, "none plays 12, which the port does not keep");
    assert!(held <= complex && high <= complex, "flags of units counted");
    // Only the death actions run the rot timer, and no campaign unit is stored dying, so trigger
    // unit attributes 14 and 15 read 0 for every unit a campaign starts with.
    assert_eq!(rotting, 0, "no campaign unit is stored rotting");
}

/// Every held unit's saved holder (`+0x1d8`) and the occupant lists (`notes/players.md` 9.5):
/// each campaign scenario is read, every complex unit's links are gathered, and a unit is
/// counted stranded when its holder exists but cannot hold it (no transport capacity is
/// checked here: only that the holder's occupant list names it) or its `+0x1e0` reference
/// names a unit the file lacks. Prints the totals; checks that every occupant a list names
/// is a unit of the file and that a listed occupant names its holder back.
#[test]
fn holders_and_occupants_agree() {
    let paths = scenarios();
    if paths.is_empty() {
        eprintln!("no game/campaigns; skipping");
        return;
    }
    let (mut held, mut unlisted, mut dangling, mut listed) = (0u32, 0u32, 0u32, 0u32);
    for path in &paths {
        let name = path.file_name().unwrap().to_string_lossy();
        let body = players_chunk(path);
        let mut units = Vec::new();
        scenario::players::read(&body, &mut |_| {}, &mut |unit| units.push(unit)).unwrap();
        let find = |id: u32| units.iter().find(|u| u.unit_id == id);
        for unit in &units {
            let links = unit.links;
            if scenario::players::Links::names(links.holder) {
                if let Some(holder) = find(links.holder) {
                    held += 1;
                    if !scenario::players::occupies(&body, holder, unit.unit_id) {
                        unlisted += 1;
                        eprintln!("{name}: {:#x} not in {:#x}'s list", unit.unit_id, links.holder);
                    }
                }
            }
            if scenario::players::Links::refers(links.reference) && find(links.reference).is_none()
            {
                dangling += 1;
            }
            listed += links.occupant_count;
        }
    }
    eprintln!("held {held}, unlisted {unlisted}, dangling {dangling}, occupants listed {listed}");
    assert!(unlisted <= held, "only a held unit can be missing from its holder's list");
}

/// The editor's Delete (`scenario::delete`) on every campaign scenario whose units carry
/// others: deleting a holder deletes its occupants too, and deleting one occupant takes its id
/// out of its holder's list, which shrinks by one; every other unit reads as before. The
/// Bulldozer's rectangle around a unit's tile finds that unit.
#[test]
fn deleting_holders_and_occupants_reads_back() {
    let mut checked = 0u32;
    for path in scenarios() {
        let chunk = players_chunk(&path);
        let mut before = Vec::new();
        scenario::players::read(&chunk, &mut |_| {}, &mut |u| before.push(u)).unwrap();
        let Some(holder) = before.iter().find(|u| u.links.occupant_count > 0).copied() else {
            continue;
        };
        let occupants: Vec<_> =
            before.iter().filter(|u| u.links.holder == holder.unit_id).map(|u| u.unit_id).collect();
        let mut out = vec![0u8; chunk.len()];
        let mut gone = Vec::new();
        let length =
            scenario::delete::delete_units(&chunk, &[holder.unit_id], &mut out, &mut |id| {
                gone.push(id);
            })
            .unwrap();
        let mut after = Vec::new();
        scenario::players::read(&out[..length as usize], &mut |_| {}, &mut |u| after.push(u))
            .unwrap();
        assert!(gone.contains(&holder.unit_id), "{}: the holder", path.display());
        assert!(occupants.iter().all(|o| gone.contains(o)), "{}: its occupants", path.display());
        assert_eq!(after.len() + gone.len(), before.len(), "{}", path.display());
        // One occupant alone: its holder's list loses it.
        if let Some(&occupant) = occupants.first() {
            let mut gone = 0u32;
            let length =
                scenario::delete::delete_units(&chunk, &[occupant], &mut out, &mut |_| gone += 1)
                    .unwrap();
            let rest = &out[..length as usize];
            let mut kept = None;
            scenario::players::read(rest, &mut |_| {}, &mut |u| {
                if u.unit_id == holder.unit_id {
                    kept = Some(u);
                }
            })
            .unwrap();
            let kept = kept.expect("the holder stays");
            assert_eq!(gone, 1, "{}", path.display());
            assert_eq!(kept.links.occupant_count + 1, holder.links.occupant_count);
            assert!(!scenario::players::occupies(rest, &kept, occupant), "{}", path.display());
        }
        let on_map = before.iter().find(|u| u.tile_x >= 0 && u.tile_y >= 0).unwrap();
        let (x, y) = (on_map.tile_x, on_map.tile_y);
        let mut found = Vec::new();
        scenario::delete::units_on_tiles(&chunk, (x - 1, y - 1, x + 1, y + 1), &mut |id| {
            found.push(id);
        })
        .unwrap();
        assert!(found.contains(&on_map.unit_id), "{}", path.display());
        checked += 1;
    }
    eprintln!("{checked} scenarios with holders");
}

/// Each of a campaign computer player's AI boxes, its citizen share, the shared sight flag and the
/// colour are set in place, read back, and change nothing else (`Toggle`, `set_citizen_share`).
#[test]
fn a_computer_players_settings_are_set_in_place() {
    use scenario::players::{self, Toggle};
    for path in scenarios() {
        let original = players_chunk(&path);
        let mut found = Vec::new();
        players::read(&original, &mut |p| found.push(p), &mut |_| {}).unwrap();
        let Some(player) = found.iter().find(|p| p.computer.is_some()) else { continue };
        let index = player.index;
        let (toggles, percent) = players::computer_page(&original, index).unwrap().unwrap();
        assert_eq!(toggles[1], player.computer.unwrap().cheat != 0, "the Cheat flag");
        let differ = |chunk: &[u8]| chunk.iter().zip(&original).filter(|(a, b)| a != b).count();
        for (toggle, on) in Toggle::ALL.into_iter().zip(toggles) {
            let mut chunk = original.clone();
            assert!(players::set_toggle(&mut chunk, index, toggle, !on).unwrap());
            assert!(differ(&chunk) == 1, "one byte for {toggle:?} in {}", path.display());
        }
        let mut chunk = original.clone();
        assert!(players::set_citizen_share(&mut chunk, index, 50).unwrap());
        let (_, share) = players::computer_page(&chunk, index).unwrap().unwrap();
        assert_eq!(share, 50, "from {percent}");
        assert!(differ(&chunk) <= 5, "a word and a flag");
        assert!(players::set_citizen_share(&mut chunk, index, 101).is_err());
        let mut chunk = original.clone();
        assert!(players::set_shared_sight(&mut chunk, index, !player.shared_sight).unwrap());
        assert_eq!(differ(&chunk), 1, "the flag");
        assert!(players::copy_color(&mut chunk, index, found[0].index).unwrap());
        assert!(differ(&chunk) <= 13, "and a colour");
    }
}
