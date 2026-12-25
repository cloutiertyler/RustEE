//! The unit AI scripts (`game/data/unit ai scripts/<group>.tai`) for the behavior groups
//! `dbobjects` names, and the stances (`dbunitbehavior`): what every unit runs by
//! (`game::behavior`). Includes are found whatever their case, as the game finds them.

use crate::files;
use game::behavior::{Behaviors, Stance};
use game::classes::{BEHAVIOR_NAME_BYTES, Class};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Actions, transitions and conditions one behavior group's table may hold.
const SCRIPT_ACTIONS_MAX: usize = 256;
const SCRIPT_TRANSITIONS_MAX: usize = 1024;
const SCRIPT_CONDITIONS_MAX: usize = 4096;
/// Behavior groups and stances the databases may name.
const BEHAVIOR_GROUPS_MAX: usize = 128;
const STANCES_MAX: usize = 16;

/// A folder's tables, one a behavior group, and how many groups they were loaded for.
type Loaded = (u32, &'static [tai::Table<'static>]);

/// The scripts and the stances; sets each class's `behavior_group`. The tables live for the
/// process: they are loaded once per data folder, and every world after borrows the same ones.
pub fn behaviors(
    root: &Path,
    objects: &[u8],
    classes: &mut [Class],
) -> Result<Behaviors<'static>, String> {
    static LOADED: std::sync::Mutex<BTreeMap<PathBuf, Loaded>> =
        std::sync::Mutex::new(BTreeMap::new());
    let mut names = vec![[0u8; BEHAVIOR_NAME_BYTES]; BEHAVIOR_GROUPS_MAX];
    let groups = game::classes::behavior_groups(objects, classes, &mut names)
        .map_err(|e| format!("behavior groups: {e:?}"))?;
    let mut stances = vec![Stance::default(); STANCES_MAX];
    let table = files::database(root, "dbunitbehavior.dat")?;
    let stance_count = game::behavior::load_stances(&table, &mut stances)
        .map_err(|e| format!("dbunitbehavior: {e:?}"))?;
    stances.truncate(stance_count as usize);
    let mut loaded = LOADED.lock().map_err(|_| "the scripts' lock".to_string())?;
    let tables = match loaded.get(root) {
        Some((count, tables)) if *count == groups => *tables,
        _ => {
            let tables = scripts(root, &names[..groups as usize])?;
            loaded.insert(root.to_path_buf(), (groups, tables));
            tables
        }
    };
    assert_eq!(tables.len(), groups as usize, "a table per behavior group");
    assert!(classes.iter().filter(|c| c.present).all(|c| u32::from(c.behavior_group) < groups));
    Ok(Behaviors { tables, stances: Vec::leak(stances) })
}

/// Loads `<name>.tai` for each behavior group name; a group with no script (an empty name)
/// gets a table holding only Idle.
fn scripts(
    root: &Path,
    names: &[[u8; BEHAVIOR_NAME_BYTES]],
) -> Result<&'static [tai::Table<'static>], String> {
    let files = files::by_stem(&root.join("game/data/unit ai scripts"), "tai")?;
    let files: &'static BTreeMap<String, Vec<u8>> = Box::leak(Box::new(files));
    let find = |wanted: &[u8]| {
        let wanted = String::from_utf8_lossy(wanted).to_lowercase();
        files.get(&wanted).map(Vec::as_slice)
    };
    let mut tables = Vec::with_capacity(names.len());
    for name in names {
        let length = name.iter().position(|b| *b == 0).unwrap_or(name.len());
        let root_script: &'static [u8] = find(&name[..length]).unwrap_or(&[]);
        let storage = tai::Storage {
            actions: Vec::leak(vec![tai::Action::default(); SCRIPT_ACTIONS_MAX]),
            transitions: Vec::leak(vec![tai::Transition::default(); SCRIPT_TRANSITIONS_MAX]),
            conditions: Vec::leak(vec![0u16; SCRIPT_CONDITIONS_MAX]),
        };
        let table = tai::load(root_script, &mut |wanted| find(wanted), storage)
            .map_err(|e| format!("{}.tai: {e:?}", String::from_utf8_lossy(&name[..length])))?;
        tables.push(table);
    }
    assert_eq!(tables.len(), names.len(), "a table per name");
    assert!(tables.iter().all(|t| !t.actions().is_empty()), "every table has Idle");
    Ok(Vec::leak(tables))
}

#[cfg(test)]
mod tests {
    use game::behavior::scriptable_action;
    use std::path::Path;

    /// The projectiles' unit classes (ballistic 9, bombs 11, missiles 12, torpedoes 20), which
    /// the port flies as `game::shots` and never as units.
    const PROJECTILES: [i32; 4] = [9, 11, 12, 20];
    /// The one action of theirs units' behavior does not run (`game::shot_entries` does).
    const SELECT_NEW_TARGET: u16 = 14000;

    /// Every class of the user's `dbobjects` that can move or fight runs a script the port knows
    /// whole, so the simulation's movement and combat for units without scripts, which has no
    /// original to compare with, never runs in a game on these files. The classes left without
    /// a script are resources and ambient things: no speed and no attack. The projectiles' scripts
    /// have an action of their own, and their classes never stand on the map as units. Skips
    /// without `game/`.
    #[test]
    fn only_still_classes_have_no_script() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        if !root.join("game/data/db/dbobjects.dat").exists() {
            return;
        }
        let tables = crate::tables::Tables::load(&root, 1.0).expect("the user's tables");
        let (mut scripted, mut still, mut projectiles) = (0u32, 0u32, 0u32);
        for (at, class) in tables.classes.iter().enumerate().filter(|(_, class)| class.present) {
            let table = &tables.behaviors.tables[usize::from(class.behavior_group)];
            // A group with no script holds Idle alone (`super::scripts`).
            if table.actions().len() > 1 {
                let missing = |a: &&tai::Action| !scriptable_action(a.id);
                let mut unknown = table.actions().iter().filter(missing);
                if PROJECTILES.contains(&class.unit_class) {
                    assert!(unknown.all(|a| a.id == SELECT_NEW_TARGET), "class {at} is a shot");
                    projectiles += 1;
                    continue;
                }
                let first = unknown.next().map(|a| a.id);
                assert_eq!(first, None, "class {at} of {} runs its script", class.unit_class);
                scripted += 1;
                continue;
            }
            assert_eq!(class.maximum_velocity, 0.0, "class {at} has no script and stands still");
            assert_eq!(class.attack, 0.0, "class {at} has no script and does no harm");
            still += 1;
        }
        assert!(scripted > still, "most classes are scripted: {scripted} and {still}");
        assert!(projectiles > 0, "the shots' classes");
        assert!(still > 0, "the resources have no script");
    }
}
