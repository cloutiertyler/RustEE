//! The custom campaign chooser (form 34, "Choose Custom Campaign Form", `notes/interface.md` 16):
//! the campaigns the player made (or installed) beside the shipped ones, their description, and
//! OK to play one on the campaign screen.
//!
//! - Open (`EEUIECCCEFormOpen::ProcessEvent` 005c335a): every file of `data\Campaigns` with a
//!   four character extension is read, the extension lower-cased; those of `.ssa` are listed
//!   by their name less it, except the shipped campaigns (`FUN_00675bfd` compares the name with
//!   the six static campaign names, 00533fd2 and its kin; `FSPath::ListFiles` returns the files
//!   in a `std::set` ordered by `strcmp` of the whole file name, `operator<` 1007fb5b, and the
//!   list adds them in that order). With none, string 0x1c07 ("No custom
//!   campaigns could be found. ...") shows and the form closes behind it; otherwise the first
//!   is selected.
//! - Selecting a campaign (`EEUIECCCESelectCampaign::ProcessEvent` 005c36b4): its archive is
//!   opened (`OpenCampaignArchive_00672f9f`) and its description fills the text box.
//! - OK (`EEUIECCCEOk::ProcessEvent` 005c388e): clears the campaign manager's list-all flag
//!   (`+0x10c`) and opens the campaign screen (form 33) on it behind "Please wait..." (0x7c62).

use std::path::Path;
use view::controls::ListBox;

/// The form and its buttons by `dbuicontrols` position (the description box is 3121, the list
/// 3122).
pub const FORM: i32 = 34;
pub const CANCEL: u32 = 3123;
pub const OK: u32 = 3124;
/// The play campaign form's Custom Campaign button.
pub const BUTTON: u32 = 402;
/// The notice shown when no custom campaign exists.
pub const NONE_FOUND: u32 = 0x1c07;
/// The campaigns that ship with the game, which are not custom: the six names `FUN_00675bfd`
/// compares with (static strings at 00913b48, 00913b30, 00913b18, 00913b00, 00913ae8 and
/// 00913ad0, set up at 00533fd2 to 005340cc from 008aa15c and its kin): the four campaigns, the
/// demo's and the learning campaign.
pub const SHIPPED: [&str; 6] =
    ["EETheGreeks", "EETheBritish", "EETheGermans", "EETheFuture", "EEDemo", "EELearningCampaign"];
/// Campaigns listed at most.
const LISTED_MAX: usize = 1024;

/// The open chooser.
#[derive(Debug)]
pub struct Screen {
    pub names: Vec<String>,
    pub list: ListBox,
    pub description: String,
}

/// The names of the custom campaigns under `root`, in the byte order of their file names.
pub fn names(root: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(root.join(crate::campaigns::FOLDER)) else {
        return Vec::new();
    };
    let mut files: Vec<(String, String)> = entries
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("ssa")))
        .filter_map(|p| {
            let file = p.file_name().and_then(|s| s.to_str())?.to_owned();
            let name = p.file_stem().and_then(|s| s.to_str())?.to_owned();
            Some((file, name))
        })
        .filter(|(_, n)| !SHIPPED.iter().any(|s| s.eq_ignore_ascii_case(n)))
        .collect();
    files.sort();
    files.truncate(LISTED_MAX);
    let found: Vec<String> = files.into_iter().map(|(_, name)| name).collect();
    assert!(found.len() <= LISTED_MAX, "bounded");
    assert!(found.iter().all(|n| !SHIPPED.contains(&n.as_str())), "no shipped campaign");
    found
}

impl Screen {
    /// The chooser over the campaigns under `root`, `page` lines showing, the first selected.
    pub fn open(root: &Path, page: u32) -> Screen {
        let names = names(root);
        let count = u32::try_from(names.len()).unwrap_or(0);
        let mut made =
            Screen { list: ListBox::new(count, page), names, description: String::new() };
        made.select(0, root);
        assert_eq!(made.list.count() as usize, made.names.len(), "a line a campaign");
        made
    }

    /// Selects `line` and shows its description (the campaign's `CampaignDescription` tag); a
    /// campaign that does not open shows none.
    pub fn select(&mut self, line: u32, root: &Path) {
        if !self.list.select(line) && self.list.selected() != Some(line) {
            return;
        }
        let name = self.names.get(line as usize).cloned().unwrap_or_default();
        self.description = crate::campaigns::Campaign::load(root, &name)
            .map(|c| c.description)
            .unwrap_or_default();
        assert_eq!(self.list.selected(), Some(line), "selected");
    }

    /// The selected campaign's name.
    pub fn selected(&self) -> Option<&str> {
        let name = self.list.selected().and_then(|l| self.names.get(l as usize));
        assert!(name.is_none() || self.list.count() > 0, "a selection in a list");
        name.map(String::as_str)
    }
}

#[cfg(test)]
mod tests {
    use super::{SHIPPED, Screen, names};

    /// A folder of the test's own with campaign files in it, as a root.
    fn root_with(files: &[&str], test: &str) -> std::path::PathBuf {
        let root = std::env::temp_dir().join(format!("ee-custom-{}-{test}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let folder = root.join(crate::campaigns::FOLDER);
        std::fs::create_dir_all(&folder).unwrap();
        for file in files {
            std::fs::write(folder.join(file), b"not an archive").unwrap();
        }
        root
    }

    /// The shipped campaigns, other extensions and folders are not listed; the rest are, in
    /// byte order, and the first is selected though a damaged one shows no description.
    #[test]
    fn only_custom_campaigns_are_listed() {
        let root = root_with(
            &[
                "EETheGreeks.ssa",
                "Zed.ssa",
                "alpha.SSA",
                "notes.txt",
                "EEDemo.ssa",
                "EELearningCampaign.ssa",
            ],
            "listed",
        );
        // The set's order is `strcmp` of the file names: capitals before lower case.
        assert_eq!(names(&root), vec!["Zed".to_owned(), "alpha".to_owned()]);
        let screen = Screen::open(&root, 8);
        assert_eq!(screen.selected(), Some("Zed"), "the first selected");
        assert!(screen.description.is_empty(), "a damaged campaign shows no description");
        assert!(SHIPPED.len() == 6);
        let _ = std::fs::remove_dir_all(&root);
        let empty = root_with(&["EETheBritish.ssa"], "empty");
        assert!(names(&empty).is_empty(), "nothing custom");
        assert_eq!(Screen::open(&empty, 8).selected(), None);
        let _ = std::fs::remove_dir_all(&empty);
    }

    /// With the user's campaigns, the shipped ones are never offered.
    #[test]
    fn the_users_shipped_campaigns_are_not_custom() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        if !root.join(crate::campaigns::FOLDER).exists() {
            eprintln!("no campaigns; skipping");
            return;
        }
        assert!(names(&root).iter().all(|n| !n.starts_with("EETheGreeks")), "not custom");
    }
}
