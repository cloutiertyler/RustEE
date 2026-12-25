//! Reads the scenario chunk (kind 6) of every campaign scenario in the user's extracted data
//! (`game/campaigns`, git-ignored, made with `cargo ssa extract`), if present: each must read
//! to its last byte, records must come with consecutive in-memory indices after the built-in
//! entries, every condition and effect reference from a trigger must name a record that exists,
//! and the totals must match what `notes/scenario-triggers-format.md` counted.

use scenario::triggers::{self, Record};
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

/// The unpacked scenario chunk of the scenario at `path`, with its version.
fn scenario_chunk(path: &PathBuf) -> (Vec<u8>, u32, u32) {
    let name = path.file_name().unwrap().to_string_lossy();
    let bytes = fs::read(path).unwrap();
    let scenario = scenario::Scenario::parse(&bytes).unwrap_or_else(|e| panic!("{name}: {e:?}"));
    for chunk in scenario.chunks() {
        let chunk = chunk.unwrap_or_else(|e| panic!("{name}: {e:?}"));
        if chunk.kind == scenario::ChunkKind::Scenario {
            let mut body = vec![0u8; chunk.unpacked_bytes() as usize];
            chunk.read_into(&mut body).unwrap_or_else(|e| panic!("{name}: {e:?}"));
            return (body, chunk.major, chunk.minor);
        }
    }
    panic!("{name}: no scenario chunk");
}

/// Totals over every file: triggers, conditions, effects, objects, areas.
type Totals = [u32; 5];

/// Reads one chunk, checks its indices and references, and adds its counts to `totals`.
fn check(name: &str, body: &[u8], major: u32, minor: u32, totals: &mut Totals) {
    let mut seen: Totals = [0; 5];
    let (mut condition_references, mut effect_references) = (Vec::new(), Vec::new());
    let summary = triggers::read(body, major, minor, &mut |record| match record {
        Record::Trigger(trigger) => {
            assert_eq!(trigger.index, seen[0], "{name}");
            condition_references.extend(trigger.conditions.map(|r| r.condition));
            effect_references.extend(trigger.effects.map(|r| r.effect));
            seen[0] += 1;
        }
        Record::Condition(condition) => {
            assert_eq!(condition.index, seen[1] + 1, "{name}");
            seen[1] += 1;
        }
        Record::Effect(effect) => {
            assert_eq!(effect.index, seen[2] + 1, "{name}");
            seen[2] += 1;
        }
        Record::Object(object) => {
            assert_eq!(object.index, seen[3] + 1, "{name}");
            seen[3] += 1;
        }
        Record::Area(area) => {
            assert_eq!(area.index, seen[4] + 2, "{name}");
            seen[4] += 1;
        }
        Record::Pending(pending) => panic!("{name}: pending effect {pending:?}"),
        Record::Extra(effect) => panic!("{name}: extra effect {effect:?}"),
    })
    .unwrap_or_else(|e| panic!("{name}: {e:?}"));
    let stated = [summary.triggers, summary.conditions, summary.effects];
    assert_eq!(stated, seen[..3], "{name}");
    assert_eq!([summary.objects, summary.areas], seen[3..], "{name}");
    assert_eq!((summary.pending, summary.dialog_messages), (0, 0), "{name}");
    assert_eq!(summary.pass_ms, 500.0, "{name}");
    // Index 0 is the built-in entry; file records are 1 to the count.
    for condition in condition_references {
        assert!(condition <= summary.conditions, "{name}: condition {condition}");
    }
    for effect in effect_references {
        assert!(effect <= summary.effects, "{name}: effect {effect}");
    }
    totals.iter_mut().zip(seen).for_each(|(total, count)| *total += count);
}

#[test]
fn every_campaign_scenario_chunk_reads_exactly() {
    let paths = scenarios();
    if paths.is_empty() {
        eprintln!("no game/campaigns; skipping");
        return;
    }
    let mut totals: Totals = [0; 5];
    for path in &paths {
        let name = path.file_name().unwrap().to_string_lossy();
        let (body, major, minor) = scenario_chunk(path);
        check(&name, &body, major, minor, &mut totals);
    }
    eprintln!("{} scenarios, totals {totals:?}", paths.len());
    assert_eq!(paths.len(), 37);
    assert_eq!(totals, [2_195, 4_427, 8_251, 3_929, 1_266]);
}

/// Every campaign scenario's chunk, read into its records and written back with
/// `triggers::write`, is the same bytes: the writer keeps every field as the file holds it.
#[test]
fn every_campaign_scenario_chunk_writes_back_byte_for_byte() {
    let paths = scenarios();
    if paths.is_empty() {
        eprintln!("no game/campaigns; skipping");
        return;
    }
    for path in &paths {
        let name = path.file_name().unwrap().to_string_lossy();
        let (body, major, minor) = scenario_chunk(path);
        let (mut t, mut c, mut e) = (Vec::new(), Vec::new(), Vec::new());
        let (mut o, mut a, mut p) = (Vec::new(), Vec::new(), Vec::new());
        let mut extra = Vec::new();
        let summary = triggers::read(&body, major, minor, &mut |record| match record {
            Record::Trigger(x) => t.push(x),
            Record::Condition(x) => c.push(x),
            Record::Effect(x) => e.push(x),
            Record::Object(x) => o.push(x),
            Record::Area(x) => a.push(x),
            Record::Pending(x) => p.push(x),
            Record::Extra(x) => extra.push(x),
        })
        .unwrap();
        let pools = triggers::Pools {
            triggers: &t,
            conditions: &c,
            effects: &e,
            objects: &o,
            areas: &a,
            pending: &p,
            extra: &extra,
        };
        let length = triggers::write::bytes(&pools, &summary).unwrap();
        assert_eq!(length as usize, body.len(), "{name}: measured");
        let mut written = vec![0u8; length as usize];
        assert_eq!(triggers::write(&pools, &summary, &mut written).unwrap(), length, "{name}");
        assert!(written == body, "{name}: written back differently");
    }
    assert_eq!(paths.len(), 37);
}

/// The cinematic speeds the campaigns' Start Cinematic effects (game kind 4) carry: the word at
/// `+0x134`, which `EESMEffect::Execute` turns into the game speed `0.1 × value + 0.1` and
/// the editor shows as `(value + 1) × 0.1`. Tallies every such effect over every campaign
/// scenario and checks the count the format note gives (46 effects) and that every value makes a
/// speed the game's own range could hold.
#[test]
fn campaign_cinematics_carry_their_speeds() {
    let paths = scenarios();
    if paths.is_empty() {
        eprintln!("no game/campaigns; skipping");
        return;
    }
    let mut speeds = std::collections::BTreeMap::<u32, u32>::new();
    for path in &paths {
        let (body, major, minor) = scenario_chunk(path);
        triggers::read(&body, major, minor, &mut |record| {
            if let Record::Effect(effect) = record {
                if effect.words.category == 5 && effect.words.game_kind == 4 {
                    *speeds.entry(effect.words.game_value).or_default() += 1;
                }
            }
        })
        .unwrap();
    }
    eprintln!("start cinematic speeds (value: count): {speeds:?}");
    // The note counts 46 effects of the kind (and 120 references to them).
    assert_eq!(speeds.values().sum::<u32>(), 46, "notes/triggers.md 4.5");
    assert_eq!(speeds.get(&9), Some(&23), "half play at speed 1.0");
    assert!(speeds.keys().all(|v| *v <= 99), "a slider's value");
}

/// Lists every campaign effect of game kind 2 (a calamity, `notes/triggers.md` 4.5) with the
/// fields `EESMEffect::Execute` (005ad29b) reads for it: the calamity (`+0x128`), the area
/// (`+0x12c`), the object (`+0x130`) and whether it strikes at the area (`+0x192`).
#[test]
fn campaign_calamities_name_their_place() {
    let paths = scenarios();
    if paths.is_empty() {
        eprintln!("no game/campaigns; skipping");
        return;
    }
    let mut found = Vec::new();
    for path in &paths {
        let (body, major, minor) = scenario_chunk(path);
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        triggers::read(&body, major, minor, &mut |record| {
            if let Record::Effect(effect) = record {
                if effect.words.category == 5 && effect.words.game_kind == 2 {
                    let w = &effect.words;
                    let place = (w.calamity_or_graphic, w.game_area, w.game_object, w.object);
                    found.push((name.clone(), place, effect.flags.game_at_area));
                }
            }
        })
        .unwrap();
    }
    for row in &found {
        eprintln!("{row:?}");
    }
    assert_eq!(found.len(), 37, "notes/triggers.md 4.5 counts 37");
    let at_area = found.iter().filter(|(_, _, at_area)| *at_area != 0).count();
    assert_eq!(at_area, 26, "26 at an area, 11 at an object (4.5.1)");
    // The category-1 object (+0x158) is never set: the place is +0x12c or +0x130.
    assert!(found.iter().all(|(_, place, _)| place.3 == 0), "no object at +0x158");
    let named = |(_, place, at_area): &&(String, (u32, u32, u32, u32), u8)| {
        if *at_area != 0 { place.1 != 0 && place.2 == 0 } else { place.2 != 0 && place.1 == 0 }
    };
    assert!(found.iter().all(|row| named(&row)), "each names the place it strikes");
}
