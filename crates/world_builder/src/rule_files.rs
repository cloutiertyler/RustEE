//! Which of the user's files decide a game: every one this crate opens to make a world, and
//! `dbpremadecivs`, which the program that plays it reads, by folder. Two machines whose copies of these differ may fall out of step in a LAN game; no other
//! file of the game's can do that. The app counts them for the LAN screen (its
//! `fingerprint_shown` and `known_files`).

/// A kind of file that decides a game.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    /// The databases: the units, the techs, the terrain and the rest of the rules.
    Tables,
    /// The civilizations' files.
    Civilizations,
    /// The unit AI scripts.
    Scripts,
    /// The models: places on them are where shots leave and units stand.
    Models,
    /// The random map scripts.
    Maps,
}

impl Kind {
    pub const ALL: [Kind; 5] =
        [Kind::Tables, Kind::Civilizations, Kind::Scripts, Kind::Models, Kind::Maps];

    /// The folder its files are in, below the root, and their extension.
    pub fn place(self) -> (&'static str, &'static str) {
        let place = match self {
            Kind::Tables => ("game/data/db", "dat"),
            Kind::Civilizations => ("game/data/civilizations", "civ"),
            Kind::Scripts => ("game/data/unit ai scripts", "tai"),
            Kind::Models => ("game/data/models", "cem"),
            Kind::Maps => (crate::map::SCRIPTS, "rmv"),
        };
        assert!(place.0.starts_with("game/"), "one of the user's folders");
        assert!(!place.1.contains('.'), "an extension alone");
        place
    }

    /// Whether the file `name` of its folder, in small letters, can decide a game. Every one can
    /// but the databases no world is made from, such as the interface's.
    pub fn decides(self, name: &str) -> bool {
        assert!(!name.is_empty(), "a file's name");
        assert!(TABLES.is_sorted(), "searched by halves");
        self != Kind::Tables || TABLES.binary_search(&name).is_ok()
    }
}

/// The premade civilizations: every machine checks a player's choice in the game against its own
/// (`game::civilization_request`). The app opens it, not this crate.
const PREMADES: &str = "dbpremadecivs.dat";

/// The databases a world is made from and played by, sorted.
pub const TABLES: [&str; 23] = [
    "dbanimals.dat",
    "dbareaeffect.dat",
    "dbcalamity.dat",
    "dbcivilization.dat",
    "dbcliffterrain.dat",
    "dbcpbehavior.dat",
    "dbeffects.dat",
    "dbevents.dat",
    "dbfamily.dat",
    "dbgamevariant.dat",
    "dbgfxeffects.dat",
    "dbgraphics.dat",
    "dbobjects.dat",
    PREMADES,
    "dbstartingresources.dat",
    "dbtechtree.dat",
    "dbterrain.dat",
    "dbterraintype.dat",
    "dbunitbehavior.dat",
    "dbunitset.dat",
    "dbupgrade.dat",
    "dbweapontohit.dat",
    "dbworld.dat",
];

#[cfg(test)]
mod tests {
    use super::{Kind, PREMADES, TABLES};
    use std::collections::BTreeSet;
    use std::path::Path;

    /// The crate's own source, but for this file.
    fn source() -> String {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let files = std::fs::read_dir(folder).expect("the crate's source").flatten();
        let files = files.map(|e| e.path()).filter(|p| !p.ends_with("rule_files.rs"));
        files.map(|p| std::fs::read_to_string(p).expect("a source file")).collect()
    }

    /// The list is every database the crate's source names and the premade civilizations, none
    /// more and none fewer: a table
    /// a world comes to be made from is counted, or this fails.
    #[test]
    fn the_tables_are_those_the_source_opens() {
        let source = source();
        let named: BTreeSet<&str> = source
            .split('"')
            .filter(|text| text.starts_with("db") && text.ends_with(".dat"))
            .chain([PREMADES])
            .collect();
        assert_eq!(named, TABLES.into_iter().collect());
    }

    /// Every folder of the user's that the source names is one of the kinds'.
    #[test]
    fn the_folders_are_those_the_source_opens() {
        let folders = Kind::ALL.map(|kind| kind.place().0);
        for (at, _) in source().match_indices("\"game/data/") {
            let rest = &source()[at + 1..];
            let path = rest.split('"').next().expect("the text's end");
            let known = folders.iter().any(|f| path == *f || path.starts_with(&format!("{f}/")));
            assert!(known, "{path} is in none of the folders counted");
        }
        assert!(source().contains("\"game/data/db\""), "the source was read");
    }

    /// Whether a database counts: one of the rules' does, the interface's and a stray copy with
    /// another name do not; every file of the other folders does.
    #[test]
    fn a_file_that_no_world_reads_does_not_count() {
        assert!(Kind::Tables.decides("dbobjects.dat"));
        assert!(!Kind::Tables.decides("dbuicontrols.dat"));
        assert!(!Kind::Tables.decides("copy of dbgamevariant.dat"));
        assert!(Kind::Scripts.decides("infantry.tai") && Kind::Maps.decides("any.rmv"));
    }
}
