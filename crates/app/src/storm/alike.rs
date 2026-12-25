//! What keeps the worlds of a LAN game one, watched while a storm plays: the interface changes
//! nothing in a world (what a person does goes out as an order, and runs in every world at its
//! tick), and after a tick every world is the same. At the first difference the worlds are
//! written out field by field, as they stood at the ticks round it.

#![cfg(test)]

use game::world::World;
use std::cell::Cell;
use std::collections::BTreeMap;
use std::io::Write;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

/// How many ticks apart the worlds are compared: a checksum folds in the whole map.
const COMPARED_EVERY: u32 = 4;
/// How many ticks apart each world is kept, and how many of those are held.
const KEPT_EVERY: u32 = 64;
const KEPT_MAX: usize = 6;

thread_local! {
    /// The person this thread plays in the storm's one LAN game: the other tests' games share
    /// the process and are not watched.
    static PERSON: Cell<Option<usize>> = const { Cell::new(None) };
    /// The tick and the checksum of the world before this person's input.
    static LEFT: Cell<Option<(u32, u64)>> = const { Cell::new(None) };
}

/// Each person's worlds at one tick.
type Kept = BTreeMap<usize, Arc<Vec<u8>>>;

/// The first checksum of each tick, and whose it was.
static AGREED: Mutex<BTreeMap<u32, (usize, u64)>> = Mutex::new(BTreeMap::new());
static KEPT: Mutex<BTreeMap<u32, Kept>> = Mutex::new(BTreeMap::new());

/// Watches the game this thread plays, as `person`.
pub fn watch(person: usize) {
    PERSON.set(Some(person));
}

/// Keeps the world's checksum as it is now, for [`unchanged`].
pub fn left(world: &World<'_>) {
    if PERSON.get().is_some() {
        LEFT.set(Some((world.tick(), world.checksum())));
    }
}

/// The world is as [`left`] found it: nothing changed it since.
pub fn unchanged(world: &World<'_>, since: &[platform::Event]) {
    let Some((tick, before)) = LEFT.take() else { return };
    if tick != world.tick() || before == world.checksum() {
        return;
    }
    panic!("tick {tick}: the input changed the world: {since:?}");
}

/// The world after a tick is as the others' after it, for a tick that is compared.
pub fn ticked(world: &mut World<'_>) {
    let Some(person) = PERSON.get().filter(|_| world.tick() % COMPARED_EVERY == 0) else { return };
    let (tick, own) = (world.tick(), world.checksum());
    // A decided game's ticks end before what orders made joins its lists, so no save is taken
    // (`crate::save_shared` refuses one).
    let waiting = world.units_waiting();
    if waiting && tick % KEPT_EVERY == 0 {
        println!("storm alike: tick {tick} person {person}: units wait, over {}", world.over());
    }
    if tick % KEPT_EVERY == 0 && !waiting {
        let mut kept = KEPT.lock().unwrap();
        let state = Arc::new(crate::snapshot(world, None));
        kept.entry(tick).or_default().insert(person, state);
        while kept.len() > KEPT_MAX {
            kept.pop_first();
        }
    }
    let (first, agreed) = *AGREED.lock().unwrap().entry(tick).or_insert((person, own));
    if agreed != own {
        let live = tell(world);
        write(&format!("tick {tick} person {person} live"), &live);
        // The others' next kept worlds are waited for.
        std::thread::sleep(std::time::Duration::from_secs(20));
        let mut kept = KEPT.lock().unwrap().clone();
        if !waiting {
            let state = Arc::new(crate::snapshot(world, None));
            kept.entry(tick).or_default().insert(person, state);
        }
        for (at, states) in &kept {
            let mut told = Vec::new();
            for (who, state) in states {
                if game::save::load_game(world, None, state).is_ok() {
                    told.push((*who, tell(world)));
                }
            }
            compare(*at, &told);
        }
        // The process ends here: the others would play on for as long as their storms last.
        say(&format!(
            "thread panicked at alike:\ntick {tick}: person {person}'s world differs from \
             person {first}'s"
        ));
        std::process::exit(101);
    }
}

/// Says `line` past the test's captured output, which the end of the process would lose.
fn say(line: &str) {
    let _ = writeln!(std::io::stderr(), "{line}");
}

/// Every field of `world` that decides later play, a line each.
fn tell(world: &World<'_>) -> Vec<String> {
    let mut lines = Vec::new();
    game::digest::tell_fields(world, &mut |name, slot, value| {
        lines.push(format!("{name} {slot}: {value:?}"));
    });
    lines
}

/// Prints the fields of each person's world at tick `at` that differ from the first's.
fn compare(at: u32, told: &[(usize, Vec<String>)]) {
    let Some(((first, wanted), others)) = told.split_first() else { return };
    for (who, lines) in others {
        let apart: Vec<_> = wanted.iter().zip(lines).filter(|(a, b)| a != b).collect();
        let names: Vec<&str> = apart.iter().filter_map(|(a, _)| a.split(':').next()).collect();
        say(&format!("alike: tick {at}: persons {first} and {who} differ in {names:?}"));
        if !apart.is_empty() {
            let of = |who: &usize| format!("tick {at} person {who}");
            write(&of(first), &apart.iter().map(|a| a.0.clone()).collect::<Vec<_>>());
            write(&of(who), &apart.iter().map(|a| a.1.clone()).collect::<Vec<_>>());
        }
    }
}

/// Writes `lines` where the storm keeps its traces, or among the temporary files.
fn write(name: &str, lines: &[String]) {
    let folder = super::asked("LOG").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    let path = folder.with_extension(format!("{name}.world").replace(' ', "-"));
    let mut file = std::fs::File::create(&path).expect("a file to write");
    for line in lines {
        writeln!(file, "{line}").expect("written");
    }
    say(&format!("alike: {}", path.display()));
}
