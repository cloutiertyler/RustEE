//! A player's progress through a campaign, kept as the original keeps it
//! (`EECampaignProgress`, `notes/scenario-campaigns-format.md` 4): an archive per player and
//! campaign, `Users\<player>\<campaign><checksum>.ssa` under the game's folder, whose tags count
//! the scenarios completed and name each with the civilization points left, and whose files are
//! the civilization the player finished each with. The campaign screen lists the scenarios from
//! it (`FillCampaignScenarioSelectForm_005c11b7`); a won campaign scenario adds to it
//! (`EEPhysics::EndGame_00545d2a`, `EECampaignProgress::SaveCompletedScenario` 006769f7).

use std::path::{Path, PathBuf};

/// The game's folder as the original's startup directory, where `Users\` lies.
pub const USERS: &str = "game/installed/Empire Earth/Users";
/// The player profile the game starts with (`DAT_00941118`, "default"); the port has no
/// profile screen **[port]**.
pub const PLAYER: &str = "default";
/// The tags (the four globals built at 00675dc1 to 00675e57, `DAT_009436c8` down to
/// `DAT_00943680`); the per-scenario two carry the index as `%s%.03d` (008b97ac).
const CHECKSUM: &str = "Checksum";
const COMPLETED: &str = "NumScenariosCompleted";
const POINTS: &str = "NumCivPointsAvailable";
const NAME: &str = "ScenarioName";
/// A list longer than this is taken as damaged and read as no progress **[port: the original
/// walks an `atoi` count until a civilization file is missing]**.
const COMPLETED_MAX: u32 = 4096;

/// The check value of a campaign file (`SumGameFileChecksum_00534814`, as
/// `EECampaignFormManager::UpdateChecksum` 00675ca2 takes it of `Campaigns\<name>.ssa`): the sum
/// of its bytes in an `int`, wrapping.
pub fn checksum(bytes: &[u8]) -> i32 {
    let sum = bytes.iter().fold(0i32, |sum, byte| sum.wrapping_add(i32::from(*byte)));
    assert!(!bytes.is_empty() || sum == 0, "nothing sums to 0");
    assert!(bytes.len() > 8_000_000 || sum >= 0, "small files sum without wrapping");
    sum
}

/// The progress file's path for `player` and `campaign` under `root`
/// (`EECampaignProgress::Load` 0067650f: `Users\` + player + `\`, then the campaign's name,
/// the checksum as `%d` and `.ssa`).
pub fn path(root: &Path, player: &str, campaign: &str, checksum: i32) -> PathBuf {
    assert!(!player.is_empty() && !campaign.is_empty(), "named");
    let found = root.join(USERS).join(player).join(format!("{campaign}{checksum}.ssa"));
    assert!(found.starts_with(root), "under the root");
    found
}

/// A completed scenario's key (`EECampaignProgress::MakeKey` 00675ef2: `%s.%s.%d` of the
/// campaign, the scenario and the checksum), which names its civilization file.
pub fn key(campaign: &str, scenario: &str, checksum: i32) -> String {
    let made = format!("{campaign}.{scenario}.{checksum}");
    assert!(made.starts_with(campaign), "the campaign first");
    assert!(made.len() > campaign.len() + scenario.len(), "and the scenario");
    made
}

/// The archive entry of `key`'s civilization (`Civilizations\` + key + `.civ`, 00943660 and
/// 00943670), lower-cased as the archive's directory keeps its names (`FSArchive::BuildFAT`).
pub fn civilization_entry(key: &str) -> String {
    let entry = format!("civilizations\\{key}.civ").to_lowercase();
    assert!(entry.ends_with(".civ"), "a civilization file");
    assert!(entry.len() > key.len(), "under its folder");
    entry
}

/// A civilization file of `name` and the power `codes` (`db::civilization`, as the
/// Civilization Builder saves one, `CivBuilderSaveCivilization`).
pub fn civilization_file(name: &[u8], codes: &[u16]) -> Vec<u8> {
    let mut file = Vec::with_capacity(8 + name.len() + 4 * codes.len());
    let length = u32::try_from(name.len()).expect("a short name");
    file.extend_from_slice(&length.to_le_bytes());
    file.extend_from_slice(name);
    file.extend_from_slice(&u32::try_from(codes.len()).expect("few powers").to_le_bytes());
    for code in codes {
        file.extend_from_slice(&u32::from(*code).to_le_bytes());
    }
    assert_eq!(file.len(), 8 + name.len() + 4 * codes.len(), "every field");
    assert!(db::civilization::Civilization::parse(&file).is_ok() || name.len() > 0x200);
    file
}

/// The C library's `atoi`: spaces, a sign, then digits, wrapping as MSVC's does in practice.
fn atoi(text: &[u8]) -> i32 {
    let text = text.trim_ascii_start();
    let (negative, digits) = match text.first() {
        Some(b'-') => (true, &text[1..]),
        Some(b'+') => (false, &text[1..]),
        _ => (false, text),
    };
    let magnitude = digits
        .iter()
        .take_while(|d| d.is_ascii_digit())
        .fold(0i32, |n, d| n.wrapping_mul(10).wrapping_add(i32::from(d - b'0')));
    let value = if negative { magnitude.wrapping_neg() } else { magnitude };
    assert!(digits.len() <= text.len(), "within the text");
    assert!(negative || value >= 0 || digits.len() >= 10, "only long numbers wrap");
    value
}

/// One completed scenario: its name as the campaign lists it, the civilization points left,
/// and the civilization file the player finished it with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Completed {
    pub scenario: String,
    pub points: i32,
    pub civilization: Vec<u8>,
}

/// The scenarios completed in one campaign, in the order they were.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Progress {
    pub completed: Vec<Completed>,
}

impl Progress {
    /// The progress `bytes` hold for `campaign` at `checksum` (`EECampaignProgress::Load`
    /// 0067650f): the count tag, then for each the name and the points (0 when the tag is
    /// missing), and its civilization file, which must be in the archive: a missing one makes
    /// the whole progress none, as a file that does not read does.
    pub fn read(bytes: &[u8], campaign: &str, checksum: i32) -> Progress {
        let Ok(archive) = ssa::Archive::parse(bytes) else { return Progress::default() };
        let tag = |key: &str| archive.tag(key.as_bytes());
        // The tag's text is read into one string again and again; a missing tag leaves the
        // last one read in it (`FSArchive::GetTag` writes only what it finds).
        let mut text = tag(COMPLETED).unwrap_or_default().to_vec();
        let count = u32::from_ne_bytes(atoi(&text).to_ne_bytes());
        if count > COMPLETED_MAX {
            return Progress::default();
        }
        let mut completed = Vec::new();
        for index in 0..count {
            if let Some(found) = tag(&format!("{NAME}{index:03}")) {
                text = found.to_vec();
            }
            let scenario = String::from_utf8_lossy(&text).into_owned();
            let points = tag(&format!("{POINTS}{index:03}")).map_or(0, atoi);
            let wanted = civilization_entry(&key(campaign, &scenario, checksum));
            let Some(civilization) = entry(&archive, &wanted) else {
                return Progress::default();
            };
            completed.push(Completed { scenario, points, civilization });
        }
        let made = Progress { completed };
        assert_eq!(made.completed.len(), count as usize, "every one read");
        assert!(made.completed.len() <= COMPLETED_MAX as usize, "bounded");
        made
    }

    /// `player`'s progress in `campaign` from the user's folder under `root`; none when there
    /// is no file.
    pub fn load(root: &Path, player: &str, campaign: &str, checksum: i32) -> Progress {
        let file = path(root, player, campaign, checksum);
        let loaded = std::fs::read(&file).map_or_else(
            |_| Progress::default(),
            |bytes| Progress::read(&bytes, campaign, checksum),
        );
        assert!(loaded.completed.len() <= COMPLETED_MAX as usize, "bounded");
        assert!(loaded.completed.iter().all(|c| !c.civilization.is_empty()), "read from files");
        loaded
    }

    /// The completed scenarios' names, in order.
    pub fn names(&self) -> Vec<String> {
        let names: Vec<String> = self.completed.iter().map(|c| c.scenario.clone()).collect();
        assert_eq!(names.len(), self.completed.len(), "a name each");
        assert!(names.iter().zip(&self.completed).all(|(n, c)| *n == c.scenario));
        names
    }

    /// The civilization `scenario` starts with (`LoadCampaignCivilization_00675f8a`): the
    /// completed names, with `scenario` appended when it is not among them (`FUN_00542061`'s
    /// exact find, then `FUN_0054227d`), are walked to the first that matches it ignoring case
    /// (`_mbsicmp`); the scenario completed just before that one gives its civilization and its
    /// points. The first scenario, or one first in the list, carries nothing.
    pub fn carried(&self, scenario: &str) -> Option<&Completed> {
        let mut names = self.names();
        if !names.iter().any(|n| n == scenario) {
            names.push(scenario.to_string());
        }
        let at = names.iter().position(|n| n.eq_ignore_ascii_case(scenario))?;
        let carried = at.checked_sub(1).and_then(|before| self.completed.get(before));
        assert!(at < names.len(), "found among the names");
        assert!(carried.is_none() || at >= 1, "only after a first");
        carried
    }

    /// `scenario` won with `points` left and `civilization` (`SaveCompletedScenario`
    /// 006769f7): a new one is added at the end; one already listed (compared ignoring case,
    /// `_mbsicmp`) keeps its place and takes the new points and civilization.
    pub fn complete(&mut self, scenario: &str, points: i32, civilization: Vec<u8>) {
        let before = self.completed.len();
        let listed = self.completed.iter_mut().find(|c| c.scenario.eq_ignore_ascii_case(scenario));
        match listed {
            Some(kept) => {
                kept.points = points;
                kept.civilization = civilization;
            }
            None => self.completed.push(Completed {
                scenario: scenario.to_string(),
                points,
                civilization,
            }),
        }
        assert!(self.completed.len() <= before + 1, "one added at most");
        assert!(self.completed.iter().any(|c| c.scenario.eq_ignore_ascii_case(scenario)));
    }

    /// The archive `SaveCompletedScenario` writes: the checksum and the count, each scenario's
    /// name and points, and the civilization files, each map in key order.
    pub fn archive(&self, campaign: &str, checksum: i32) -> Result<Vec<u8>, String> {
        let mut tags: Vec<(String, String)> = vec![
            (CHECKSUM.to_string(), checksum.to_string()),
            (COMPLETED.to_string(), self.completed.len().to_string()),
        ];
        let mut files: Vec<(String, &[u8])> = Vec::new();
        for (index, done) in self.completed.iter().enumerate() {
            tags.push((format!("{NAME}{index:03}"), done.scenario.clone()));
            tags.push((format!("{POINTS}{index:03}"), done.points.to_string()));
            let name = civilization_entry(&key(campaign, &done.scenario, checksum));
            files.push((name, &done.civilization));
        }
        tags.sort();
        files.sort_by(|a, b| a.0.cmp(&b.0));
        files.dedup_by(|a, b| a.0 == b.0);
        let tags: Vec<(&[u8], &[u8])> =
            tags.iter().map(|(k, v)| (k.as_bytes(), v.as_bytes())).collect();
        let files: Vec<ssa::write::File<'_>> =
            files.iter().map(|(n, d)| ssa::write::File { name: n.as_bytes(), data: d }).collect();
        let room = 1024
            + files.iter().map(|f| f.name.len() + 2 * f.data.len() + 64).sum::<usize>()
            + tags.iter().map(|(k, v)| k.len() + v.len() + 16).sum::<usize>();
        let mut output = vec![0u8; room];
        let written = ssa::write::write(&files, &tags, &mut output)
            .map_err(|e| format!("{campaign}: progress: {e:?}"))?;
        output.truncate(written as usize);
        assert!(ssa::Archive::parse(&output).is_ok(), "an archive the reader reads");
        assert_eq!(Progress::read(&output, campaign, checksum), *self, "reads back");
        Ok(output)
    }

    /// Writes the progress for `player` under `root`, making the folder.
    pub fn save(
        &self,
        root: &Path,
        player: &str,
        campaign: &str,
        checksum: i32,
    ) -> Result<(), String> {
        let bytes = self.archive(campaign, checksum)?;
        let file = path(root, player, campaign, checksum);
        if let Some(folder) = file.parent() {
            std::fs::create_dir_all(folder).map_err(|e| format!("{}: {e}", folder.display()))?;
        }
        std::fs::write(&file, &bytes).map_err(|e| format!("{}: {e}", file.display()))?;
        assert!(!bytes.is_empty(), "an archive");
        assert!(file.starts_with(root), "under the root");
        Ok(())
    }
}

/// The unpacked bytes of entry `name` (compared ignoring case, as the archive finds files).
fn entry(archive: &ssa::Archive<'_>, name: &str) -> Option<Vec<u8>> {
    let found = archive
        .entries()
        .map_while(Result::ok)
        .find(|e| e.name.eq_ignore_ascii_case(name.as_bytes()))?;
    let mut bytes = vec![0u8; found.unpacked_bytes() as usize];
    let read = found.read_into(&mut bytes).ok()?;
    bytes.truncate(read as usize);
    assert!(bytes.len() <= found.unpacked_bytes() as usize, "what the entry holds");
    Some(bytes)
}

/// The scenario list's lines from the campaign's `scenarios` and the `completed` names
/// (`FillCampaignScenarioSelectForm_005c11b7`), as (campaign index, marked completed):
/// normally, for each completed position whose name is in the campaign the scenario at that
/// position, marked, then the scenario after the last completed, unmarked, if there is one;
/// with `all` (the learning campaign, `StartCampaign` 005d1aab's flag) every scenario, marked
/// when completed.
pub fn listed(scenarios: &[String], completed: &[String], all: bool) -> Vec<(usize, bool)> {
    let mut lines = Vec::new();
    if all {
        for (index, name) in scenarios.iter().enumerate() {
            lines.push((index, completed.contains(name)));
        }
    } else {
        for index in 0..=completed.len() {
            if index >= scenarios.len() {
                continue;
            }
            match completed.get(index) {
                Some(done) if scenarios.contains(done) => lines.push((index, true)),
                Some(_) => {}
                None => lines.push((index, false)),
            }
        }
    }
    assert!(lines.len() <= scenarios.len(), "a line a scenario at most");
    assert!(lines.iter().all(|(i, _)| *i < scenarios.len()), "the campaign's scenarios");
    lines
}

/// The line the screen selects as it opens (`SelectNextScenario` 005c1a82): the last; with
/// `all`, the first not completed, else the last. `None` with no lines.
pub fn next_line(lines: &[(usize, bool)], all: bool) -> Option<usize> {
    let first_open = all.then(|| lines.iter().position(|(_, done)| !done)).flatten();
    let chosen = first_open.or_else(|| lines.len().checked_sub(1));
    assert!(chosen.is_none_or(|c| c < lines.len()), "a listed line");
    assert!(!lines.is_empty() || chosen.is_none(), "none without lines");
    chosen
}

/// A campaign scenario being played: where its progress goes when it is won.
#[derive(Clone, Debug)]
pub struct Game {
    pub root: PathBuf,
    /// The player profile whose progress the game reads and keeps (`DAT_0094111c`, [`PLAYER`]
    /// until one is chosen).
    pub player: String,
    pub campaign: String,
    pub scenario: String,
    pub checksum: i32,
    /// The campaign's `RequiredCivName` tag (empty without one), which names the person's
    /// civilization as the game sets up ([`Game::civilization_name`]).
    pub required_civilization: String,
    /// Each player's civilization as a civilization file, by slot.
    pub civilizations: std::collections::BTreeMap<u8, Vec<u8>>,
    pub saved: bool,
}

impl Game {
    /// The campaign game a scenario path names: a scenario written out by the campaign screen
    /// (`crate::campaigns::OUT`, then the campaign's folder) whose campaign archive opens.
    pub fn for_scenario(
        root: &Path,
        scenario: Option<&str>,
        civilizations: std::collections::BTreeMap<u8, Vec<u8>>,
    ) -> Option<Game> {
        let scenario = Path::new(scenario?);
        let folder = scenario.parent()?;
        let campaign = folder.file_name()?.to_str()?.to_string();
        let out = root.join(crate::campaigns::OUT);
        let under = folder.parent()?;
        if under != out && !under.ends_with(crate::campaigns::OUT) {
            return None;
        }
        let file = scenario.file_name()?.to_str()?;
        let archive = root.join(crate::campaigns::FOLDER).join(format!("{campaign}.ssa"));
        let bytes = std::fs::read(archive).ok()?;
        let required_civilization = ssa::Archive::parse(&bytes)
            .ok()
            .and_then(|a| a.tag(b"RequiredCivName").map(|t| String::from_utf8_lossy(t).into()))
            .unwrap_or_default();
        let game = Game {
            root: root.to_path_buf(),
            player: PLAYER.to_string(),
            scenario: crate::campaigns::line_of(file),
            checksum: checksum(&bytes),
            required_civilization,
            campaign,
            civilizations,
            saved: false,
        };
        assert!(!game.campaign.is_empty() && !game.scenario.is_empty(), "named");
        assert!(!game.saved, "not won yet");
        Some(game)
    }

    /// The name the person's civilization takes in this campaign game: the campaign's
    /// `RequiredCivName`. The campaign screen's start (`EEUIESIEStart::ProcessEvent` 005d77db,
    /// with the briefing manager's `+0xa3`) copies the campaign's strings into the lobby's
    /// options (`+0x3bc` from the campaign manager's `+0xf0`, the archive's `RequiredCivName`
    /// as `OpenCampaignArchive_00672f9f` keeps it at `+0x9c`; `+0x3fc` its checksum), and
    /// `EEWorld::SetUpGame` (0052f0e4) names the local player's civilization (`player+0x468`,
    /// whose name `+0x20` the status box shows) with it through
    /// `EEGameOptions::GetCampaignMapName` and `EECivilization::SetName_00521eb4`, after the
    /// carried civilization file named it. `None` when the tag is empty, which leaves the
    /// scenario's own name.
    pub fn civilization_name(&self) -> Option<&str> {
        let name = Some(self.required_civilization.as_str()).filter(|n| !n.is_empty());
        assert!(name.is_none_or(|n| !n.contains('\0')), "a tag's text");
        assert!(!self.campaign.is_empty(), "a campaign's");
        name
    }

    /// The civilization this scenario starts with, from the player's progress
    /// ([`Progress::carried`]), if any.
    pub fn carried(&self) -> Option<Completed> {
        let progress = Progress::load(&self.root, &self.player, &self.campaign, self.checksum);
        let carried = progress.carried(&self.scenario).cloned();
        assert!(carried.as_ref().is_none_or(|c| !c.civilization.is_empty()), "a file read");
        assert!(!self.saved || carried.is_none() || !progress.completed.is_empty());
        carried
    }

    /// The person in `slot` has won with `points` left: the progress gains the scenario
    /// (`EEPhysics::EndGame_00545d2a` loads it and calls `SaveCompletedScenario`), once.
    pub fn won(&mut self, slot: u8, points: i32) -> Result<(), String> {
        if self.saved {
            return Ok(());
        }
        self.saved = true;
        let (campaign, checksum) = (self.campaign.as_str(), self.checksum);
        let mut progress = Progress::load(&self.root, &self.player, campaign, checksum);
        let civilization =
            self.civilizations.get(&slot).cloned().unwrap_or_else(|| civilization_file(b"", &[]));
        progress.complete(&self.scenario, points, civilization);
        progress.save(&self.root, &self.player, campaign, checksum)?;
        assert!(self.saved, "once");
        assert!(!progress.completed.is_empty(), "the scenario kept");
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The keys, the file's path and the checksum as the original builds them.
    #[test]
    fn names_and_checksums_follow_the_original() {
        assert_eq!(checksum(&[1, 2, 250]), 253);
        assert_eq!(checksum(&[]), 0);
        assert_eq!(
            key("EETheGreeks", "A Conqueror is Born", -5),
            "EETheGreeks.A Conqueror is Born.-5"
        );
        assert_eq!(civilization_entry("EETheGreeks.A b.7"), "civilizations\\eethegreeks.a b.7.civ");
        let found = path(Path::new("r"), "default", "EETheGreeks", 123);
        assert!(found.ends_with("Users/default/EETheGreeks123.ssa"));
        assert_eq!(atoi(b"  42x"), 42);
        assert_eq!(atoi(b"-7"), -7);
        assert_eq!(atoi(b""), 0);
    }

    /// Progress written reads back: names, points and civilizations; winning a listed one
    /// again keeps its place; a missing civilization file makes it none.
    #[test]
    fn progress_round_trips() {
        let civilization = civilization_file(b"Greek", &[65, 70]);
        let mut progress = Progress::default();
        progress.complete("First", 10, civilization.clone());
        progress.complete("Second", 0, civilization.clone());
        progress.complete("first", 25, civilization.clone());
        assert_eq!(progress.names(), ["First", "Second"]);
        assert_eq!(progress.completed[0].points, 25);
        let bytes = progress.archive("EETheGreeks", 99).unwrap();
        assert_eq!(Progress::read(&bytes, "EETheGreeks", 99), progress);
        assert_eq!(Progress::read(&bytes, "EETheGreeks", 98), Progress::default(), "other key");
        assert_eq!(Progress::read(b"junk", "EETheGreeks", 99), Progress::default());
    }

    /// The list as the filler makes it: completed positions marked, then the next one; the
    /// learning campaign's flag lists all; the selection goes to the last line, or with the
    /// flag the first open one.
    #[test]
    fn the_list_shows_what_the_original_would() {
        let campaign: Vec<String> = ["a", "b", "c"].iter().map(|s| (*s).to_string()).collect();
        assert_eq!(listed(&campaign, &[], false), [(0, false)]);
        let done = vec!["a".to_string()];
        assert_eq!(listed(&campaign, &done, false), [(0, true), (1, false)]);
        assert_eq!(listed(&campaign, &done, true), [(0, true), (1, false), (2, false)]);
        let every: Vec<String> = campaign.clone();
        assert_eq!(listed(&campaign, &every, false), [(0, true), (1, true), (2, true)]);
        assert_eq!(next_line(&listed(&campaign, &done, false), false), Some(1));
        assert_eq!(next_line(&listed(&campaign, &done, true), true), Some(1));
        assert_eq!(next_line(&[], false), None);
    }

    /// The civilization a scenario starts with is the one kept for the scenario completed just
    /// before it in the progress: a new scenario after the last completed takes the last; a
    /// replayed one (found ignoring case) the one before it; the first nothing.
    #[test]
    fn a_scenario_carries_the_civilization_completed_before_it() {
        let mut progress = Progress::default();
        assert!(progress.carried("First").is_none(), "nothing completed");
        progress.complete("First", 10, civilization_file(b"Greek", &[65]));
        progress.complete("Second", 30, civilization_file(b"Roman", &[70]));
        assert_eq!(progress.carried("Third").map(|c| c.points), Some(30), "after the last");
        assert_eq!(progress.carried("second").map(|c| c.scenario.as_str()), Some("First"));
        assert!(progress.carried("First").is_none(), "the first carries nothing");
    }

    /// The C library's `atoi` as the tags are read: leading spaces, a plus or minus, digits up
    /// to the first other character, and a wrap past `i32` as MSVC's does in practice.
    #[test]
    fn atoi_reads_what_the_c_library_reads() {
        assert_eq!(atoi(b"+12"), 12);
        assert_eq!(atoi(b"\t 5 6"), 5, "stops at the space");
        assert_eq!(atoi(b"abc"), 0);
        assert_eq!(atoi(b"-"), 0);
        assert_eq!(atoi(b"007"), 7);
        assert_eq!(atoi(b"2147483647"), i32::MAX);
        assert_eq!(atoi(b"2147483648"), i32::MIN, "wraps");
    }

    /// `SumGameFileChecksum_00534814` sums bytes in an `int`: 255s add up, and the sum wraps
    /// rather than overflowing for a file of 8 million bytes or more.
    #[test]
    #[allow(clippy::cast_possible_truncation, clippy::cast_possible_wrap)]
    fn the_checksum_sums_bytes() {
        assert_eq!(checksum(&[255; 4]), 1020);
        assert_eq!(checksum(&vec![255u8; 9_000_000]), (9_000_000u64 * 255) as u32 as i32);
    }

    /// The file's path is `Users\<player>\<campaign><checksum>.ssa` with the checksum as `%d`,
    /// negative ones included (`EECampaignProgress::Load` 0067650f).
    #[test]
    fn the_path_carries_the_checksum_as_a_signed_number() {
        let found = path(Path::new("r"), "tyler", "EEThe Romans", -42);
        assert!(found.ends_with("Users/tyler/EEThe Romans-42.ssa"), "{found:?}");
        assert_eq!(PLAYER, "default");
        assert_eq!(USERS, "game/installed/Empire Earth/Users");
    }

    /// A file that is not there is no progress, and a file written reads back through
    /// `load`, in a folder `save` makes.
    #[test]
    fn saving_makes_the_folder_and_loading_reads_it() {
        let root = std::env::temp_dir().join(format!("ee-progress-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        assert_eq!(Progress::load(&root, "default", "C", 5), Progress::default(), "no file");
        let mut progress = Progress::default();
        progress.complete("One", 3, civilization_file(b"Roman", &[1]));
        progress.save(&root, "default", "C", 5).unwrap();
        assert!(path(&root, "default", "C", 5).exists());
        assert_eq!(Progress::load(&root, "default", "C", 5), progress);
        assert_eq!(Progress::load(&root, "other", "C", 5), Progress::default(), "per player");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// An archive holding no count tag reads as no scenarios completed (`atoi` of nothing),
    /// not as an error.
    #[test]
    fn a_missing_count_is_none_completed() {
        let mut output = vec![0u8; 4096];
        let tags: [(&[u8], &[u8]); 1] = [(b"Checksum", b"9")];
        let written = ssa::write::write(&[], &tags, &mut output).unwrap();
        output.truncate(written as usize);
        assert_eq!(Progress::read(&output, "C", 9), Progress::default());
    }

    /// A count past 4096 is taken as damage (the port's bound), and a count whose civilization
    /// file is not in the archive makes the whole progress none.
    #[test]
    fn a_damaged_count_or_a_missing_civilization_is_no_progress() {
        let mut output = vec![0u8; 4096];
        let tags: [(&[u8], &[u8]); 1] = [(b"NumScenariosCompleted", b"5000")];
        let written = ssa::write::write(&[], &tags, &mut output).unwrap();
        assert_eq!(Progress::read(&output[..written as usize], "C", 1), Progress::default());
        let tags: [(&[u8], &[u8]); 2] =
            [(b"NumScenariosCompleted", b"1"), (b"ScenarioName000", b"Lost")];
        let written = ssa::write::write(&[], &tags, &mut output).unwrap();
        assert_eq!(Progress::read(&output[..written as usize], "C", 1), Progress::default());
    }

    /// A missing name tag keeps the last one read in the buffer, and a missing points tag is
    /// 0 (`FSArchive::GetTag` writes only what it finds): two scenarios with one name tag are
    /// both called that, and their civilization files are one.
    #[test]
    fn a_missing_name_repeats_the_last_one() {
        let civilization = civilization_file(b"X", &[]);
        let entry_name = civilization_entry(&key("C", "Only", 2));
        let files = [ssa::write::File { name: entry_name.as_bytes(), data: &civilization }];
        let tags: [(&[u8], &[u8]); 2] =
            [(b"NumScenariosCompleted", b"2"), (b"ScenarioName000", b"Only")];
        let mut output = vec![0u8; 4096];
        let written = ssa::write::write(&files, &tags, &mut output).unwrap();
        let read = Progress::read(&output[..written as usize], "C", 2);
        assert_eq!(read.names(), ["Only", "Only"]);
        assert!(read.completed.iter().all(|c| c.points == 0));
    }

    /// A name the campaign does not hold is skipped but still counts its position; completed
    /// names past the campaign's end add no line.
    #[test]
    fn unknown_and_surplus_completions_make_no_lines() {
        let campaign: Vec<String> = ["a", "b"].iter().map(|s| (*s).to_string()).collect();
        let strange = vec!["zzz".to_string()];
        assert_eq!(listed(&campaign, &strange, false), [(1, false)]);
        let long: Vec<String> = ["a", "b", "c", "d"].iter().map(|s| (*s).to_string()).collect();
        assert_eq!(listed(&campaign, &long, false), [(0, true), (1, true)]);
        assert!(listed(&[], &[], false).is_empty());
        assert!(listed(&[], &[], true).is_empty());
    }

    /// With `all` the selection is the first scenario not completed, or the last when all are
    /// done; without it, always the last.
    #[test]
    fn the_opening_selection() {
        let lines = [(0, true), (1, true), (2, false), (3, false)];
        assert_eq!(next_line(&lines, true), Some(2));
        assert_eq!(next_line(&lines, false), Some(3));
        assert_eq!(next_line(&[(0, true), (1, true)], true), Some(1));
        assert_eq!(next_line(&[], true), None);
    }

    /// A game is a campaign game only for a scenario in the campaign screen's output folder
    /// whose campaign archive opens; any other path, or none, is not one.
    #[test]
    fn only_the_campaign_screens_scenarios_are_campaign_games() {
        let root = std::env::temp_dir().join("ee-no-such-root");
        let none = std::collections::BTreeMap::new();
        assert!(Game::for_scenario(&root, None, none.clone()).is_none());
        assert!(Game::for_scenario(&root, Some("loose.scn"), none.clone()).is_none());
        assert!(Game::for_scenario(&root, Some("/a/b/c.scn"), none.clone()).is_none());
        let inside = root.join(crate::campaigns::OUT).join("EEX").join("one.scn");
        assert!(
            Game::for_scenario(&root, inside.to_str(), none).is_none(),
            "no campaign archive to open"
        );
    }

    /// A British campaign game names the person's civilization from the archive's
    /// `RequiredCivName` ("British"), which the status box shows where Waterloo's own player
    /// record leaves it empty; the name goes to the person's slot only, keeping its player name.
    /// Skips without the user's campaigns.
    #[test]
    fn a_campaign_game_names_the_persons_civilization() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        let scenario = root.join(crate::campaigns::OUT).join("EETheBritish").join("x.scn");
        let none = std::collections::BTreeMap::new();
        let Some(game) = Game::for_scenario(&root, scenario.to_str(), none) else {
            eprintln!("no British campaign archive; skipping");
            return;
        };
        assert_eq!(game.civilization_name(), Some("British"));
        let mut labels = crate::sim::Labels::new();
        labels.insert(1, ("Duke of Wellington".into(), String::new()));
        labels.insert(3, ("French".into(), "French".into()));
        let options = crate::parse(&["--player".into(), "1".into()]).unwrap();
        let game = crate::name_civilization(&mut labels, Some(game), &options).unwrap();
        assert_eq!(labels[&1], ("Duke of Wellington".into(), "British".into()));
        assert_eq!(labels[&3].1, "French", "another player's own name kept");
        let unnamed = Game { required_civilization: String::new(), ..game };
        assert_eq!(unnamed.civilization_name(), None);
    }

    /// The civilization file is a length-prefixed name and a counted list of 32-bit codes.
    #[test]
    fn the_civilization_file_layout() {
        let file = civilization_file(b"Ab", &[7, 0x102]);
        assert_eq!(file[..4], 2u32.to_le_bytes());
        assert_eq!(&file[4..6], b"Ab");
        assert_eq!(file[6..10], 2u32.to_le_bytes());
        assert_eq!(file[10..14], 7u32.to_le_bytes());
        assert_eq!(file[14..18], 0x102u32.to_le_bytes());
        assert_eq!(file.len(), 18);
    }
}
