//! Whether the user's game files are copies RustEE knows (`known_files.tsv`): the files that decide
//! a game (`world_builder::rule_files`), each against the same file of every edition we have had to
//! look at. A person whose files are other than those is told so in a LAN game's room, and plays
//! **[port]**; the original adds its files up and refuses who has another sum (00537fe5,
//! `notes/network_transport.md` 6).
//!
//! A file we do not know may be a normal edition we have never seen, so [`warning`] claims no
//! more than that it differs. What is told:
//!
//! - a file of a known name with bytes of no known copy;
//! - a file every known copy has, missing. A random map's script is let off, since the
//!   editions have different ones, and the room tells who lacks its map.
//!
//! - a known copy with which a game goes otherwise than with NeoEE's file, since every LAN room of
//!   the port plays as NeoEE: host and joiner both claim its version and content
//!   (`original_won_join::NEOEE_CONTENT`, in `crate::won`). Those are 1.13's
//!   `dbstartingresources` (other amounts in two presets) and three Plains map scripts of the first
//!   release. The archive's tables, and 1.13's `dbworld`, have other bytes than NeoEE's but give
//!   the same game, because the port supplies what NeoEE's change or add (`game::set_up`'s population
//!   limit, `game::victory::WONDERS_MAX`, `game::agreed::NEOEE_PRESETS` and `game::variant`), so
//!   they are not told of.
//!
//! A file of a name no known copy has says nothing: the rules open files by name, so it is never
//! opened, or it is a random map or a civilization of the person's own.
//!
//! The table holds numbers alone, three a line: the kind (its place in `Kind::ALL`), the number
//! of the file's name and the number of its name and bytes, both FNV-1a; and the word `other` after
//! a copy with which a game goes otherwise than with NeoEE's. To add an edition, lay its
//! files out as `game/` has them and run the test `the_users_files_are_known` with `EE_ROOT` the
//! folder `game` is in: it prints the lines the table lacks.

use crate::fingerprint::Fingerprint;
use std::collections::{BTreeMap, BTreeSet};
use world_builder::rule_files::Kind;

const TABLE: &str = include_str!("known_files.tsv");

/// One of the user's files: its kind, the number of its name in small letters, and the number of
/// its name and bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct File {
    pub kind: Kind,
    pub name: u64,
    pub bytes: u64,
}

impl File {
    pub fn new(kind: Kind, name: &str, bytes: &[u8]) -> File {
        assert!(!name.is_empty(), "a file's name");
        assert!(name == name.to_lowercase(), "in small letters");
        let mut named = Fingerprint::NEW;
        named.file(name, []);
        let mut whole = Fingerprint::NEW;
        whole.file(name, bytes.iter().copied());
        let file = File { kind, name: named.number(), bytes: whole.number() };
        assert!(!bytes.is_empty() || file.name == file.bytes, "an empty file is its name");
        file
    }
}

/// How a person's files stand to the known ones, each list in the kinds' order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Differing {
    /// The kinds of which a file is no known copy, or is missing.
    pub unknown: Vec<Kind>,
    /// The kinds of which a file is a known copy, but not one that plays as NeoEE's.
    pub other: Vec<Kind>,
}

/// The table's files, and whether a game goes otherwise with each than with NeoEE's. A line that is
/// not three numbers is a mistake of ours.
fn known(table: &str) -> impl Iterator<Item = (File, bool)> + '_ {
    assert!(!table.is_empty(), "a table");
    table.lines().filter(|line| !line.starts_with('#')).map(|line| {
        let mut words = line.split('\t');
        let mut word = || words.next().expect("three numbers a line");
        let kind: usize = word().parse().expect("a kind");
        let mut number = || u64::from_str_radix(word(), 16).expect("a number in hexadecimal");
        let file = File { kind: Kind::ALL[kind], name: number(), bytes: number() };
        let mark = words.next();
        assert!(mark.is_none_or(|word| word == "other"), "the one mark there is");
        assert!(words.next().is_none(), "nothing after the mark");
        assert!(file.name != 0 && file.bytes != 0, "whole numbers");
        (file, mark.is_some())
    })
}

/// How the files `found` stand to the known ones.
pub fn differing(found: &[File]) -> Differing {
    let differs = differing_from(TABLE, found);
    assert!(differs.unknown.is_sorted(), "in the kinds' order");
    assert!(!found.is_empty() || !differs.unknown.is_empty(), "no files are no copy");
    differs
}

fn differing_from(table: &str, found: &[File]) -> Differing {
    let mut copies: BTreeMap<(Kind, u64), Vec<(u64, bool)>> = BTreeMap::new();
    for (file, other) in known(table) {
        copies.entry((file.kind, file.name)).or_default().push((file.bytes, other));
    }
    let (mut unknown, mut others) = (BTreeSet::new(), BTreeSet::new());
    let held: BTreeSet<(Kind, u64)> = found.iter().map(|f| (f.kind, f.name)).collect();
    for file in found {
        let Some(of_name) = copies.get(&(file.kind, file.name)) else { continue };
        match of_name.iter().find(|copy| copy.0 == file.bytes) {
            None => _ = unknown.insert(file.kind),
            Some((_, true)) => _ = others.insert(file.kind),
            Some((_, false)) => {}
        }
    }
    let missing = copies.keys().filter(|key| key.0 != Kind::Maps && !held.contains(key));
    unknown.extend(missing.map(|key| key.0));
    assert!(unknown.len() <= Kind::ALL.len(), "each once");
    assert!(held.len() <= found.len(), "no more names than files");
    assert!(!copies.is_empty(), "a table");
    Differing { unknown: unknown.into_iter().collect(), other: others.into_iter().collect() }
}

/// The kinds as the person reads them.
fn words(kinds: &[Kind]) -> String {
    assert!(!kinds.is_empty(), "something to name");
    assert!(kinds.is_sorted() && kinds.len() <= Kind::ALL.len(), "each kind once");
    let words = kinds.iter().map(|kind| match kind {
        Kind::Tables => "unit stats and rules",
        Kind::Civilizations => "civilizations",
        Kind::Scripts => "AI scripts",
        Kind::Models => "models",
        Kind::Maps => "random maps",
    });
    words.collect::<Vec<_>>().join(", ")
}

/// What a person whose files stand so is told; none when a LAN game plays with them as with
/// NeoEE's.
pub fn warning(differs: &Differing) -> Option<String> {
    let mut text = String::new();
    if !differs.unknown.is_empty() {
        let list = words(&differs.unknown);
        text += &format!("Some of your game files differ from the copies RustEE knows ({list}). ");
    }
    if !differs.other.is_empty() {
        let list = words(&differs.other);
        text += &format!(
            "Some of your game files are from another edition than NeoEE, which this game plays \
             as ({list}). "
        );
    }
    if text.is_empty() {
        return None;
    }
    text += "A LAN game with others may go out of step. The data number at the foot of the screen \
             should be the same for everybody.";
    assert!(text.len() < 480, "short");
    assert!(!text.contains('\n'), "a line of chat");
    Some(text)
}

#[cfg(test)]
mod tests {
    use super::{Differing, File, TABLE, differing, differing_from, known, warning};
    use std::collections::{BTreeMap, BTreeSet};
    use world_builder::rule_files::Kind;

    /// The lines of `files` as the table writes them.
    fn lines(files: &[File]) -> String {
        let line = |f: &File| {
            let kind = Kind::ALL.iter().position(|k| *k == f.kind).unwrap();
            format!("{kind}\t{:016x}\t{:016x}\n", f.name, f.bytes)
        };
        files.iter().map(line).collect()
    }

    /// Two copies of a table and one of a script and a map: every known copy passes, changed
    /// bytes, a missing script and both at once are found by kind, and a file of an unknown name
    /// or a missing map is not.
    #[test]
    fn changed_and_missing_files_are_found_by_kind() {
        let base = File::new(Kind::Tables, "dbworld.dat", b"base");
        let other = File::new(Kind::Tables, "dbworld.dat", b"the community's");
        let script = File::new(Kind::Scripts, "walk.tai", b"walk");
        let map = File::new(Kind::Maps, "plains.rmv", b"flat");
        let table = lines(&[base, other, script, map]);
        let of = |files: &[File]| {
            let differs = differing_from(&table, files);
            assert_eq!(differs.other, [], "no copy is marked");
            differs.unknown
        };
        assert_eq!(of(&[base, script, map]), []);
        assert_eq!(of(&[other, script]), [], "another edition, without the map");
        let own = File::new(Kind::Maps, "mine.rmv", b"my own");
        assert_eq!(of(&[base, script, own]), [], "a map of the person's own");
        let changed = File::new(Kind::Tables, "dbworld.dat", b"changed");
        assert_eq!(of(&[changed, script]), [Kind::Tables]);
        assert_eq!(of(&[base]), [Kind::Scripts], "missing");
        let hilly = File::new(Kind::Maps, "plains.rmv", b"hilly");
        assert_eq!(of(&[changed, hilly]), [Kind::Tables, Kind::Scripts, Kind::Maps]);
        // A number of one kind is not another's.
        let misplaced = File { kind: Kind::Models, ..script };
        assert_eq!(of(&[base, misplaced]), [Kind::Scripts]);
    }

    /// A known copy that plays otherwise than NeoEE's is told apart from an unknown one, and
    /// from another known copy that plays the same.
    #[test]
    fn a_copy_of_another_edition_is_known_but_told() {
        let of = |bytes: &[u8]| File::new(Kind::Tables, "dbstartingresources.dat", bytes);
        let (neoee, archive, base) = (of(b"neoee"), of(b"archive"), of(b"1.13"));
        let table = lines(&[neoee, archive]) + lines(&[base]).trim_end() + "\tother\n";
        let other = Differing { unknown: vec![], other: vec![Kind::Tables] };
        assert_eq!(differing_from(&table, &[neoee]), Differing::default());
        assert_eq!(differing_from(&table, &[archive]), Differing::default());
        assert_eq!(differing_from(&table, &[base]), other);
        let unknown = Differing { unknown: vec![Kind::Tables], other: vec![] };
        assert_eq!(differing_from(&table, &[of(b"changed")]), unknown);
    }

    /// The warning names the kinds, says no more than is so of a normal edition we do not know,
    /// and is not there when nothing differs.
    #[test]
    fn the_warning_names_the_kinds() {
        assert_eq!(warning(&Differing::default()), None);
        let unknown = vec![Kind::Tables, Kind::Scripts];
        let text = warning(&Differing { unknown, other: vec![] }).unwrap();
        assert!(text.contains("(unit stats and rules, AI scripts)"), "{text}");
        assert!(text.contains("data number"), "{text}");
        assert!(!text.contains("changed") && !text.contains("NeoEE"), "{text}");
        let other = warning(&Differing { unknown: vec![], other: vec![Kind::Maps] }).unwrap();
        assert!(other.contains("than NeoEE, which this game plays as (random maps)"), "{other}");
        assert!(!other.contains("RustEE knows"), "{other}");
        let every = Kind::ALL.to_vec();
        let both = warning(&Differing { unknown: every.clone(), other: every }).unwrap();
        assert!(both.is_ascii() && both.contains("RustEE knows") && both.contains("NeoEE"));
    }

    /// The committed table reads whole: no line twice, files of every kind, every table the
    /// rules open, and of every name a copy that plays as NeoEE's.
    #[test]
    fn the_table_reads() {
        let mut names: BTreeMap<(Kind, u64), Vec<u64>> = BTreeMap::new();
        let mut alike = BTreeSet::new();
        for (file, other) in known(TABLE) {
            if !other {
                alike.insert((file.kind, file.name));
            }
            let copies = names.entry((file.kind, file.name)).or_default();
            assert!(!copies.contains(&file.bytes), "a line twice: {file:?}");
            copies.push(file.bytes);
        }
        assert!(names.keys().all(|name| alike.contains(name)), "a copy that plays as NeoEE's");
        for kind in Kind::ALL {
            assert!(names.keys().any(|k| k.0 == kind), "{kind:?}");
        }
        for table in world_builder::rule_files::TABLES {
            let name = File::new(Kind::Tables, table, b"").name;
            assert!(names.contains_key(&(Kind::Tables, name)), "{table}");
        }
    }

    /// The user's own files, or those under `EE_ROOT`, are known; the lines the table lacks are
    /// printed. A model no graphic names is left out of them, since no world opens it. Skips
    /// without files.
    #[test]
    fn the_users_files_are_known() {
        let given = std::env::var_os("EE_ROOT").map(std::path::PathBuf::from);
        let here = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let root = given.as_deref().unwrap_or(&here);
        let graphics = std::fs::read(root.join("game/data/db/dbgraphics.dat"));
        let opened = graphics.map(|g| world_builder::model_table::file_names(&g).unwrap());
        let mut found = Vec::new();
        for (kind, name, path) in crate::fingerprint_shown::files_of(root) {
            let stem = name.trim_end_matches(".cem");
            if kind == Kind::Models && !opened.as_ref().is_ok_and(|o| o.contains(stem)) {
                continue;
            }
            found.push(File::new(kind, &name, &std::fs::read(path).unwrap()));
        }
        if found.is_empty() {
            eprintln!("no game files; skipping");
            return;
        }
        let table: Vec<File> = known(TABLE).map(|(file, _)| file).collect();
        let new: Vec<File> = found.iter().copied().filter(|f| !table.contains(f)).collect();
        print!("{}", lines(&new));
        assert!(new.is_empty(), "{} files are not known", new.len());
        if opened.is_ok() {
            assert_eq!(differing(&found).unknown, []);
            assert!(given.is_some() || differing(&found).other.is_empty(), "plays as NeoEE's");
            found.remove(0);
            assert_eq!(differing(&found).unknown.len(), 1, "one gone");
        }
    }
}
