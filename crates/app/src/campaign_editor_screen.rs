//! The campaign editor's screen (form 24, "Campaign Editor Form"; `notes/scenario-editor.md`
//! 7.1), reached from the game tools menu (form 9) as the original reaches it, on the campaign
//! being made (`crate::campaign_editor::Draft`).
//!
//! `EEUIECEOpen::ProcessEvent` (005bf7bf) starts a new campaign (`FUN_005c0211`: `New`, the
//! campaign list's choice cleared, the password box emptied) and fills the form
//! (`RefreshCampaignEditorForm_005c0593`): the name, author, e-mail and description boxes from
//! the campaign; the campaign files (`FUN_005c0d76`), the scenarios on offer (`FUN_005c0e14`)
//! and the campaign's scenarios (`FUN_005c0f59`) in their lists, each keeping the line chosen;
//! and `UpdatePages` (005c070a) shows the editing controls (group 1) for a campaign that is
//! unlocked and their disabled stand-ins (group 2) for one that is not. The buttons:
//!
//! - Add (`EEUIECEAddScenario` 005bf93b): the scenario chosen on offer is added, and the lists
//!   refreshed; Remove (005bf99c) takes the campaign's chosen scenario out.
//! - Up and Down (005bf9fd, 005bfa61): the chosen scenario moves a place (`MoveScenario`) and
//!   the line chosen follows it (`FUN_005c019f`).
//! - Save (`SaveCampaign` 005bfad2, `EEUIECECampaignSaveContinued` 005bfb4e): "Saving" (0x7c62),
//!   then the boxes read into the campaign (`FUN_005c04a0`), validated and saved; a refusal
//!   shows its string, else the campaign files are listed again.
//! - The background picture (`BACKGROUND`), the required civilization and the custom files
//!   (`ASSETS`) are shown and read with the rest.
//! - A campaign chosen in the files' list (`EEUIECECampaignSelected` 005bfbf0), New (005bffc8),
//!   Back (`EEUIECEMainScreen` 005c005b) and Scenario Editor (005c0103) each ask first when the
//!   campaign has changes not saved (`CampaignEditorHasUnsavedChanges_005bfc5f`: 0x1bf9,
//!   0x1bf3, 0x1bfa, 0x1bfa), Yes saving before going on and No going on; then the campaign
//!   chosen opens (`OpenCampaign` 005bfe35), a new one starts, or the screen leaves.
//! - Delete (`EEUIECECampaignDelete` 005bff2a): with a campaign file chosen, asks (0x271d) and
//!   deletes it (`DeleteSelectedCampaign` 005c0312), then opens the next or starts a new one;
//!   with none chosen it says so (0x1c28).
//!
//! The password: a campaign with one is locked (`GetIsUnlocked` 00674737) until the same one is
//! entered in the password box and Password OK (`EEUIECEPasswordEntered` 005bfed9) reads the
//! boxes (`SetPassword`); the file keeps it encrypted (`scenario::campaign_password`). A locked
//! campaign shows group 2, its texts in labels ([`STAND_INS`]), and its password box. Save shows "Saving" (0x7c62, a message without OK) for a frame, as the original
//! posts the saving to run after the box is up (`FUN_005bfad2`). The Scenario Editor button
//! opens the editor on a new blank map (`crate::new_map`), the menus closing behind it **[port]**.

use crate::campaign_editor::{
    DIFFERS, Draft, Folders, NONE, NOT_DELETED, NOT_ON_DISK, NOT_OPENED, Refusal,
};
use std::path::{Path, PathBuf};
use view::controls::{ListBox, TextBox};

/// The game tools menu (form 9), the main menu's Game Tools button, its Scenario Editor,
/// Campaign Editor and Return to Main buttons.
pub const TOOLS_FORM: i32 = 9;
pub const GAME_TOOLS: u32 = 352;
pub const TOOLS_SCENARIO_EDITOR: u32 = 232;
pub const TOOLS_CAMPAIGN_EDITOR: u32 = 233;
pub const TOOLS_RETURN: u32 = 388;
/// The campaign editor's form and its controls, by `dbuicontrols` position.
pub const FORM: i32 = 24;
pub const SAVE: u32 = 897;
pub const DELETE: u32 = 898;
pub const ADD: u32 = 909;
pub const REMOVE: u32 = 910;
pub const UP: u32 = 911;
pub const DOWN: u32 = 912;
pub const SCENARIO_EDITOR: u32 = 913;
pub const BACK: u32 = 914;
pub const NEW: u32 = 2985;
pub const PASSWORD_OK: u32 = 2986;
/// The password box, the last of [`BOXES`].
pub const PASSWORD_BOX: u32 = 2924;
/// The three lists: the campaign files, the scenarios on offer, the campaign's scenarios.
pub const CAMPAIGNS: u32 = 903;
pub const AVAILABLE: u32 = 907;
pub const IN_CAMPAIGN: u32 = 908;
/// The custom files the campaign carries, a list to look at (`ShowScenarioList` 005c0eb2).
pub const ASSETS: u32 = 3008;
/// The background picture's combo box (`UIFileComboBox`): string 0x4e29, "<NONE>", then every
/// `.jpg` of `data\Scenarios\` (`EEUIECEOpen` sets its search path).
pub const BACKGROUND: u32 = 3106;
const NONE_STRING: u32 = 0x4e29;
/// The labels a locked campaign shows its texts in, with the box or combo each stands for
/// (`ShowTitle` 005c07f9, `ShowFileName` 005c0791, `ShowDescription` 005c0cb2, `ShowAuthor`
/// 005c0a77, `ShowFirstScenario` 005c0bc1: named for other fields in the decompilation).
const STAND_INS: [(u32, u32); 5] =
    [(2914, AUTHOR), (2915, EMAIL), (2916, DESCRIPTION), (3107, BACKGROUND), (3235, CIVILIZATION)];
/// The text boxes: name, author, e-mail, description, civilization and password, with their most
/// characters **[port: the records' limits are not read]**.
pub const BOXES: [(u32, u32); 6] =
    [(895, 64), (896, 64), (900, 64), (904, 512), (CIVILIZATION, 64), (PASSWORD_BOX, 32)];
const NAME: u32 = 895;
const AUTHOR: u32 = 896;
const EMAIL: u32 = 900;
const DESCRIPTION: u32 = 904;
/// The civilization the campaign requires (`RequiredCivName`).
const CIVILIZATION: u32 = 3234;
/// The tab groups `UpdatePages` shows: the editing controls, or their disabled stand-ins.
pub const UNLOCKED_GROUP: i32 = 1;
pub const LOCKED_GROUP: i32 = 2;
/// The strings the screen shows; "Saving" has no OK button.
pub const SAVING: u32 = 0x7c62;
pub const ASK_OPEN: u32 = 0x1bf9;
pub const ASK_NEW: u32 = 0x1bf3;
pub const ASK_LEAVE: u32 = 0x1bfa;
pub const ASK_DELETE: u32 = 0x271d;
pub const NONE_CHOSEN: u32 = 0x1c28;
/// The answers a question sends back, past every control position: Yes saves first, No goes on
/// without saving, each with the control that asked **[port]**.
pub const SAVE_FIRST: u32 = 0x0002_0000;
pub const WITHOUT_SAVING: u32 = 0x0004_0000;
/// A line chosen in the campaign files' list, sent back by its question's answer as the
/// control, `OPEN_LINE | line` **[port]**.
pub const OPEN_LINE: u32 = 0x0001_0000;
/// Lines a list shows until the form that draws it gives it its own page.
const PAGE: u32 = 12;
const LISTED_MAX: usize = 4096;

const _: () = assert!(SAVE_FIRST > OPEN_LINE && WITHOUT_SAVING > SAVE_FIRST, "apart");

/// What a press asks of the menus.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Press {
    Stay,
    /// Leave for this form.
    Leave(i32),
    /// Leave for the scenario editor (`OpenScenarioEditor_005c016b`).
    Edit,
    /// Show this in a message box.
    Say(Refusal),
    /// Show "Saving" and save on the next frame ([`Screen::continue_save`]).
    Saving,
    /// Ask string `id`; Yes sends back `yes`, No `no`.
    Ask {
        id: u32,
        yes: u32,
        no: u32,
    },
}

/// The screen's state.
#[derive(Clone, Debug)]
pub struct Screen {
    pub draft: Draft,
    root: PathBuf,
    pub campaigns: Vec<String>,
    pub campaign_list: ListBox,
    pub available: Vec<String>,
    pub available_list: ListBox,
    pub in_list: ListBox,
    /// The custom files listed ([`ASSETS`]) and the list's lines.
    pub assets: Vec<String>,
    pub assets_list: ListBox,
    /// The background combo's lines and the one chosen.
    pub pictures: Vec<String>,
    pub picture: u32,
    /// What listing the custom files found missing, for a message box.
    pub notice: Option<Refusal>,
    pub boxes: std::collections::BTreeMap<u32, TextBox>,
    pub focus: Option<u32>,
    /// The four texts of a new campaign (strings 0x1bd1 to 0x1bd4), kept for New.
    new_texts: [String; 4],
    /// The four lists' scroll bars, in [`Screen::list_mut`]'s order.
    scrolling: [view::scroll::Scrolling; 4],
    /// The boxes' layouts, from `dbuicontrols`.
    places: std::collections::BTreeMap<u32, view::layout::Layout>,
}

/// The stems of the files in `folder` with `extension`, in byte order (`Sort_Stride20_006752fa`
/// by `_mbscmp`), at most [`LISTED_MAX`].
fn stems(folder: &Path, extension: &str) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(folder) else { return Vec::new() };
    let mut found: Vec<String> = entries
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case(extension)))
        .filter_map(|p| p.file_stem().and_then(|s| s.to_str()).map(str::to_owned))
        .take(LISTED_MAX)
        .collect();
    found.sort();
    assert!(found.len() <= LISTED_MAX, "a bounded list");
    assert!(found.windows(2).all(|w| w[0] <= w[1]), "sorted");
    found
}

/// The background combo's lines: `none`, then the `.jpg` files of `folder`, sorted.
fn pictures(folder: &Path, none: String) -> Vec<String> {
    let mut lines: Vec<String> =
        stems(folder, "jpg").into_iter().map(|stem| format!("{stem}.jpg")).collect();
    lines.insert(0, none);
    assert!(lines.len() <= LISTED_MAX + 1, "a bounded list");
    assert!(lines[1..].iter().all(|l| l.ends_with(".jpg")), "pictures");
    lines
}

/// The string a campaign's text names (`EEGetLanguageStringReference` 0066338a): a text of two
/// pieces about colons whose first starts with a number, as `1234::The Greeks`, is string 1234
/// of `Language.dll`, what follows being for whoever reads the file.
fn string_reference(text: &str) -> Option<u32> {
    let mut pieces = text.split(':').filter(|p| !p.is_empty());
    let (first, second, third) = (pieces.next()?, pieces.next(), pieces.next());
    if second.is_none() || third.is_some() {
        return None;
    }
    let first = first.trim_start();
    let digits = first.len() - first.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    assert!(digits <= first.len(), "a part of the piece");
    assert!(first.is_char_boundary(digits), "digits are a byte each");
    first[..digits].parse().ok()
}

/// `text`, or the string it names when `Language.dll` at `root` has it (`EETranslateString`
/// 00662f26).
fn translated(root: &Path, text: String) -> String {
    let Some(id) = string_reference(&text) else { return text };
    let dll = crate::hud::language_dll(root);
    let found = crate::message_box::string(dll.as_deref(), id);
    assert!(text.contains(':'), "a reference");
    assert!(found.chars().count() <= 512, "a string of the file");
    if found.is_empty() { text } else { found }
}

/// A list of `count` lines keeping `kept`'s choice when it still names a line.
fn relisted(count: usize, kept: Option<u32>) -> ListBox {
    let count = u32::try_from(count).expect("a bounded list");
    let mut list = ListBox::new(count, PAGE);
    if let Some(line) = kept.filter(|l| *l < count) {
        list.select(line);
    }
    assert_eq!(list.count(), count, "a line each");
    assert!(list.selected().is_none_or(|l| l < count), "a listed line");
    list
}

impl Screen {
    /// The screen opened (`EEUIECEOpen`): a new campaign, the lists filled from the user's
    /// files at `root`, `string` giving the language's strings.
    pub fn open(root: &Path, string: &dyn Fn(u32) -> String) -> Screen {
        let new_texts = [0x1bd1, 0x1bd2, 0x1bd3, 0x1bd4].map(string);
        let boxes = BOXES.iter().map(|(p, limit)| (*p, TextBox::new(*limit, false))).collect();
        let mut screen = Screen {
            draft: Draft::new(&|id| string(id)),
            root: root.to_path_buf(),
            campaigns: Vec::new(),
            campaign_list: ListBox::new(0, PAGE),
            available: Vec::new(),
            available_list: ListBox::new(0, PAGE),
            in_list: ListBox::new(0, PAGE),
            assets: Vec::new(),
            assets_list: ListBox::new(0, PAGE),
            pictures: pictures(&Folders::of(root).scenarios, string(NONE_STRING)),
            picture: 0,
            notice: None,
            boxes,
            focus: Some(NAME),
            new_texts,
            scrolling: Default::default(),
            places: places(root),
        };
        screen.scan();
        screen.refresh();
        assert!(screen.draft.new, "a new campaign");
        assert_eq!(screen.boxes.len(), BOXES.len(), "a box each");
        screen
    }

    /// `ScanCampaignAndScenarioFiles_0067483e`, as the screen opens and after a campaign is
    /// opened or saved: the campaign files, the game's own left out (`CampaignIdFromName`
    /// 00675bfd), and the scenarios on offer, which are the folder's without the campaign's own.
    /// Of those the first whose copy in the campaign's file sums to something else than the
    /// folder's is returned, as the string that says so (0x7c67), once a scan.
    fn scan(&mut self) -> Option<Refusal> {
        self.campaigns = crate::custom_campaign::names(&self.root);
        let folders = Folders::of(&self.root);
        let (own, offered): (Vec<String>, Vec<String>) = stems(&folders.scenarios, "scn")
            .into_iter()
            .partition(|stem| self.draft.scenarios.contains(stem));
        self.available = offered;
        let path = self.file(&self.draft.name);
        let saved =
            if own.is_empty() { Vec::new() } else { std::fs::read(path).unwrap_or_default() };
        let differs =
            own.iter().find(|s| crate::campaign_editor::copy_differs(&saved, &folders, s));
        assert!(own.len() <= self.draft.scenarios.len(), "the campaign's own");
        assert!(!self.available.iter().any(|s| own.contains(s)), "not offered twice");
        differs.map(|s| Refusal::with(DIFFERS, vec![self.draft.name.clone(), s.clone()]))
    }

    /// Where campaign `name`'s file is.
    fn file(&self, name: &str) -> PathBuf {
        let path = self.root.join(crate::campaigns::FOLDER).join(format!("{name}.ssa"));
        // A nameless campaign's file is ".ssa", which has no extension as paths count them.
        assert!(path.as_os_str().to_string_lossy().ends_with(".ssa"), "an archive's name");
        assert!(path.starts_with(&self.root), "under the user's files");
        path
    }

    /// `RefreshCampaignEditorForm_005c0593`: the boxes from the campaign, the three lists
    /// again, each keeping its choice.
    pub fn refresh(&mut self) {
        let texts = [
            (NAME, self.draft.name.clone()),
            (AUTHOR, self.draft.author.clone()),
            (EMAIL, self.draft.email.clone()),
            (DESCRIPTION, self.draft.description.clone()),
            (CIVILIZATION, self.draft.civilization.clone()),
        ];
        for (position, text) in texts {
            // `ShowName` 005c0c53 and `ShowDescription` 005c0cb2 translate what they show.
            let shown = matches!(position, NAME | DESCRIPTION);
            let text = if shown { translated(&self.root, text) } else { text };
            if let Some(text_box) = self.boxes.get_mut(&position) {
                text_box.clear();
                text.chars().for_each(|c| {
                    text_box.insert(c);
                });
            }
        }
        self.show_background();
        self.refresh_lists();
        assert!((self.picture as usize) < self.pictures.len(), "a picture's line");
        assert_eq!(self.text(NAME).is_empty(), self.draft.name.is_empty(), "shown");
    }

    /// The lists again, each keeping its choice, the boxes as they are: all that Add
    /// (005bf93b) and Remove (005bf99c) refresh, so that what is being typed stays.
    fn refresh_lists(&mut self) {
        self.campaign_list = relisted(self.campaigns.len(), self.campaign_list.selected());
        self.available_list = relisted(self.available.len(), self.available_list.selected());
        self.in_list = relisted(self.draft.scenarios.len(), self.in_list.selected());
        match self.draft.assets(&Folders::of(&self.root)) {
            Ok(assets) => self.assets = assets,
            Err(refusal) => {
                self.assets.clear();
                self.notice = Some(refusal);
            }
        }
        self.assets_list = relisted(self.assets.len(), None);
        assert!(self.assets.iter().all(|a| a.contains('\\')), "each under its directory");
        assert!(self.assets.len() < 1 << 16, "a campaign's files");
        assert_eq!(self.in_list.count() as usize, self.draft.scenarios.len(), "a line each");
        assert_eq!(self.campaign_list.count() as usize, self.campaigns.len(), "a line each");
    }

    /// `ShowAuthor` (005c0a77, the background picture): the combo's line of the campaign's
    /// picture, looked up without case; "<NONE>" when the folder holds no such file.
    fn show_background(&mut self) {
        let wanted = &self.draft.background;
        let line = self.pictures.iter().position(|p| p.eq_ignore_ascii_case(wanted));
        self.picture = u32::try_from(line.unwrap_or(0)).expect("a bounded list");
        assert!((self.picture as usize) < self.pictures.len(), "a line of the combo");
        assert!(!self.pictures.is_empty(), "\"<NONE>\" at least");
    }

    /// What box or combo `position` stands for shows: its text.
    fn shown(&self, position: u32) -> String {
        if position == BACKGROUND {
            return self.pictures[self.picture as usize].clone();
        }
        assert!(BOXES.iter().any(|(b, _)| *b == position), "a box");
        assert!(self.boxes.contains_key(&position), "a box of the form");
        self.text(position)
    }

    /// The group `UpdatePages` shows: the editing controls of an unlocked campaign, the
    /// disabled stand-ins of a locked one.
    pub fn group(&self) -> i32 {
        let unlocked = self.draft.unlocked();
        let group = if unlocked { UNLOCKED_GROUP } else { LOCKED_GROUP };
        assert!(group == UNLOCKED_GROUP || group == LOCKED_GROUP, "one of two");
        assert!(unlocked || !self.draft.new, "a new campaign is unlocked");
        group
    }

    /// The text in box `position`.
    pub fn text(&self, position: u32) -> String {
        let typed: String =
            self.boxes.get(&position).map_or_else(String::new, |b| b.text().iter().collect());
        assert!(typed.chars().count() <= 512, "a box's text");
        typed
    }

    /// `FUN_005c04a0`: the boxes read into the campaign; whether a text changed.
    fn read_boxes(&mut self) -> bool {
        let before = self.draft.clone();
        self.draft.name = self.text(NAME);
        self.draft.author = self.text(AUTHOR);
        self.draft.email = self.text(EMAIL);
        self.draft.description = self.text(DESCRIPTION);
        self.draft.civilization = self.text(CIVILIZATION);
        // The combo's first line stands for no picture, whatever the language calls it.
        let none = self.draft.background.is_empty() || self.draft.background == NONE;
        if self.picture != 0 {
            self.draft.background = self.shown(BACKGROUND);
        } else if !none {
            NONE.clone_into(&mut self.draft.background);
        }
        let password = self.text(PASSWORD_BOX);
        self.draft.enter_password(&password);
        let changed = self.draft != before;
        assert!(changed || self.draft == before, "read");
        assert!(self.draft.changed, "SetPassword marks the campaign changed");
        assert!(self.draft.scenarios == before.scenarios, "the list untouched");
        changed
    }

    /// `CampaignEditorHasUnsavedChanges_005bfc5f`: of an unlocked campaign, whether it changed
    /// (`+0xe9`), or the name, author, e-mail or password box holds other text than it. The
    /// description, the civilization and the picture are not compared, as the original does not.
    pub fn unsaved(&self) -> bool {
        let differs = self.text(NAME) != self.draft.name
            || self.text(AUTHOR) != self.draft.author
            || self.text(EMAIL) != self.draft.email
            || self.text(PASSWORD_BOX) != self.draft.entered;
        let unsaved = self.draft.unlocked() && (self.draft.changed || differs);
        assert!(!unsaved || self.draft.unlocked(), "a locked campaign has nothing to save");
        assert!(unsaved || !self.draft.changed || !self.draft.unlocked(), "a change is unsaved");
        unsaved
    }

    /// The campaign's chosen scenario.
    fn chosen_in_campaign(&self) -> Option<String> {
        let chosen = self.in_list.selected().and_then(|l| self.draft.scenarios.get(l as usize));
        assert!(chosen.is_none() || !self.draft.scenarios.is_empty(), "from the list");
        chosen.cloned()
    }

    /// What Save does after "Saving" was shown (`EEUIECECampaignSaveContinued` 005bfb4e): the
    /// boxes read in and the campaign saved, the refusal's string when it does not.
    pub fn continue_save(&mut self) -> Press {
        match self.save() {
            Ok(None) => Press::Stay,
            Ok(Some(said)) | Err(said) => Press::Say(said),
        }
    }

    /// Save: the boxes read in, validated and saved (`EEUIECECampaignSaveContinued`); the
    /// refusal when it does not, and what the listing of the files again has to say.
    pub fn save(&mut self) -> Result<Option<Refusal>, Refusal> {
        self.read_boxes();
        let saved = self.draft.save(&self.root)?;
        let said = self.scan();
        self.refresh();
        if let Some(line) = self.campaigns.iter().position(|c| *c == self.draft.name) {
            self.campaign_list.select(u32::try_from(line).expect("a bounded list"));
        }
        assert!(!self.draft.changed, "saved");
        assert!(saved.is_absolute() == self.root.is_absolute(), "under the user's files");
        Ok(said)
    }

    /// New (`FUN_005c0211`): a new campaign, the files' choice cleared, the password emptied. The
    /// old campaign's scenarios go back on offer (`New` 0067446a removes each).
    pub fn start_new(&mut self) {
        for stem in self.draft.scenarios.clone() {
            self.take_out(&stem);
        }
        let texts = self.new_texts.clone();
        self.draft = Draft::new(&|id| {
            usize::try_from(id - 0x1bd1)
                .ok()
                .and_then(|at| texts.get(at))
                .cloned()
                .unwrap_or_default()
        });
        self.campaign_list = ListBox::new(self.campaign_list.count(), PAGE);
        if let Some(password) = self.boxes.get_mut(&PASSWORD_BOX) {
            password.clear();
        }
        self.refresh();
        assert!(self.draft.new && !self.draft.changed, "new and unchanged");
        assert!(self.campaign_list.selected().is_none(), "no file chosen");
    }

    /// `AddScenario` (00674264): scenario `stem`, when it is on offer, moves from there to the
    /// end of the campaign; whether it did.
    fn put_in(&mut self, stem: &str) -> bool {
        let Some(at) = self.available.iter().position(|s| s == stem) else { return false };
        self.available.remove(at);
        let added = self.draft.add(stem);
        assert!(self.draft.scenarios.iter().any(|s| s == stem), "in the campaign");
        assert!(!self.available.iter().any(|s| s == stem), "off the offer");
        added
    }

    /// `RemoveScenario` (00674fe3): scenario `stem` taken out of the campaign and back on offer,
    /// in order, whether or not the folder has its file; whether the campaign had it.
    fn take_out(&mut self, stem: &str) -> bool {
        if !self.draft.remove(stem) {
            return false;
        }
        self.available.push(stem.to_owned());
        self.available.sort();
        assert!(self.available.iter().any(|s| s == stem), "on offer");
        assert!(!self.draft.scenarios.iter().any(|s| s == stem), "out of the campaign");
        true
    }

    /// The campaign in file `name`, its listed scenarios all on the disk
    /// (`OpenCampaignArchive_00672f9f` with its flag set), or the loader's refusal.
    fn read(&self, name: &str) -> Result<Draft, Refusal> {
        let bytes = std::fs::read(self.file(name)).map_err(|_| Refusal::plain(NOT_OPENED))?;
        let draft = Draft::load(&bytes)?;
        let folders = Folders::of(&self.root);
        let on_disk = |s: &String| crate::campaign_editor::scenario_on_disk(&folders, s);
        if let Some(gone) = draft.scenarios.iter().find(|s| !on_disk(s)) {
            return Err(Refusal::with(NOT_ON_DISK, vec![format!("{gone}.scn")]));
        }
        assert!(!draft.new, "from a file");
        assert!(draft.entered.is_empty(), "no password entered yet");
        Ok(draft)
    }

    /// `OpenCampaign` (005bfe35): campaign file `line` read, the password entered and its box
    /// emptied (`Load` 00675108 clears `+0xd4`); the loader's refusal said and a new campaign
    /// when it cannot be.
    pub fn open_line(&mut self, line: u32) -> Press {
        let Some(name) = self.campaigns.get(line as usize).cloned() else { return Press::Stay };
        let draft = match self.read(&name) {
            Ok(draft) => draft,
            Err(refusal) => {
                self.start_new();
                return Press::Say(refusal);
            }
        };
        self.draft = draft;
        let said = self.scan();
        self.campaign_list.select(line);
        if let Some(password) = self.boxes.get_mut(&PASSWORD_BOX) {
            password.clear();
        }
        self.refresh();
        assert!(!self.draft.changed, "as saved");
        assert!(!self.draft.new, "an opened campaign");
        said.map_or(Press::Stay, Press::Say)
    }

    /// A line chosen in the campaign files' list: opened, or asked about first.
    pub fn choose_campaign(&mut self, line: u32) -> Press {
        if self.unsaved() {
            let control = OPEN_LINE | line;
            return Press::Ask {
                id: ASK_OPEN,
                yes: SAVE_FIRST | control,
                no: WITHOUT_SAVING | control,
            };
        }
        assert!(line < OPEN_LINE, "a line below the flag");
        assert!(self.campaigns.len() <= LISTED_MAX, "a bounded list");
        self.open_line(line)
    }

    /// A press of `control` on the screen, or an answer a question sent back.
    pub fn press(&mut self, control: u32) -> Press {
        let (save_first, without) = (control & SAVE_FIRST != 0, control & WITHOUT_SAVING != 0);
        if save_first || without {
            let mut asked = control & !(SAVE_FIRST | WITHOUT_SAVING);
            if save_first {
                // The campaign asked for keeps its name when the save adds a line before it.
                let chosen = (asked & OPEN_LINE != 0)
                    .then(|| self.campaigns.get((asked & !OPEN_LINE) as usize).cloned())
                    .flatten();
                if let Err(refusal) = self.save() {
                    return Press::Say(refusal);
                }
                let line = chosen.and_then(|name| self.campaigns.iter().position(|c| *c == name));
                if let Some(line) = line {
                    asked = OPEN_LINE | u32::try_from(line).expect("a bounded list");
                }
            }
            return self.go_on(asked);
        }
        let asks =
            |id: u32| Press::Ask { id, yes: SAVE_FIRST | control, no: WITHOUT_SAVING | control };
        let pressed = match control {
            ADD => {
                let chosen =
                    self.available_list.selected().and_then(|l| self.available.get(l as usize));
                if let Some(stem) = chosen.cloned() {
                    self.put_in(&stem);
                    self.refresh_lists();
                }
                Press::Stay
            }
            REMOVE | UP | DOWN => self.change_list(control),
            SAVE if self.draft.unlocked() => Press::Saving,
            // `EEUIECEPasswordEntered` (005bfed9): the boxes read, the password set, the form
            // shown again, which locks or unlocks it.
            PASSWORD_OK => {
                self.read_boxes();
                self.refresh();
                Press::Stay
            }
            NEW | BACK | SCENARIO_EDITOR if self.unsaved() => {
                asks(if control == NEW { ASK_NEW } else { ASK_LEAVE })
            }
            NEW | BACK | SCENARIO_EDITOR => self.go_on(control),
            DELETE => match self.campaign_list.selected() {
                Some(_) => Press::Ask { id: ASK_DELETE, yes: WITHOUT_SAVING | DELETE, no: 0 },
                None => Press::Say(Refusal::plain(NONE_CHOSEN)),
            },
            _ => Press::Stay,
        };
        assert!(self.in_list.count() as usize == self.draft.scenarios.len(), "a line each");
        pressed
    }

    /// Remove, Up and Down on the campaign's chosen scenario.
    fn change_list(&mut self, control: u32) -> Press {
        let Some(stem) = self.chosen_in_campaign() else { return Press::Stay };
        let line = self.in_list.selected().unwrap_or(0);
        let by = match control {
            UP => -1,
            DOWN => 1,
            _ => 0,
        };
        let done = if by == 0 { self.take_out(&stem) } else { self.draft.move_by(&stem, by) };
        if by == 0 {
            self.refresh_lists();
        } else {
            self.refresh();
        }
        // The line chosen follows the scenario moved (`FUN_005c019f`).
        if done && by != 0 {
            let next = i64::from(line) + i64::from(by);
            if let Ok(next) = u32::try_from(next) {
                self.in_list.select(next);
            }
        }
        assert!(control == REMOVE || control == UP || control == DOWN, "a list button");
        Press::Stay
    }

    /// What a press does once nothing is left to ask: a campaign opened, a new one, the screen
    /// left, or the chosen campaign file deleted.
    fn go_on(&mut self, control: u32) -> Press {
        let gone = match control {
            NEW => {
                self.start_new();
                Press::Stay
            }
            BACK => Press::Leave(crate::hud::MAIN_MENU_FORM),
            SCENARIO_EDITOR => Press::Edit,
            DELETE => self.delete_chosen(),
            line if line & OPEN_LINE != 0 => self.open_line(line & !OPEN_LINE),
            _ => Press::Stay,
        };
        assert!(control & (SAVE_FIRST | WITHOUT_SAVING) == 0, "the answer's flags taken off");
        gone
    }

    /// `DeleteSelectedCampaign` (005c0312) and what follows (`OnDeleteCampaign` 005c0357): the
    /// chosen file deleted (`EECampaignEditorBehavior::Delete` 0067458a) and taken off the list,
    /// the campaign no longer changed, then the campaign at its line opened, or a new one. A
    /// file that cannot be deleted is said so (0x1bd7) and everything stays as it was.
    fn delete_chosen(&mut self) -> Press {
        let Some(line) = self.campaign_list.selected() else { return Press::Stay };
        let Some(name) = self.campaigns.get(line as usize).cloned() else { return Press::Stay };
        if std::fs::remove_file(self.file(&name)).is_err() {
            return Press::Say(Refusal::plain(NOT_DELETED));
        }
        self.campaigns.remove(line as usize);
        self.draft.changed = false;
        self.refresh();
        assert!(!self.campaigns.contains(&name), "no longer listed");
        assert_eq!(self.campaign_list.count() as usize, self.campaigns.len(), "a line each");
        if (line as usize) < self.campaigns.len() {
            return self.open_line(line);
        }
        self.start_new();
        Press::Stay
    }

    /// The lines of list `position`.
    pub fn lines(&self, position: u32) -> (&[String], &ListBox) {
        let lines = match position {
            CAMPAIGNS => (self.campaigns.as_slice(), &self.campaign_list),
            AVAILABLE => (self.available.as_slice(), &self.available_list),
            ASSETS => (self.assets.as_slice(), &self.assets_list),
            _ => (self.draft.scenarios.as_slice(), &self.in_list),
        };
        assert_eq!(lines.0.len(), lines.1.count() as usize, "a line each");
        lines
    }

    /// The list at `position` and its scroll bar's state, to choose a line in and to scroll.
    pub fn list_mut(&mut self, position: u32) -> (&mut ListBox, &mut view::scroll::Scrolling) {
        let [campaigns, available, assets, within] = &mut self.scrolling;
        let list = match position {
            CAMPAIGNS => (&mut self.campaign_list, campaigns),
            AVAILABLE => (&mut self.available_list, available),
            ASSETS => (&mut self.assets_list, assets),
            _ => (&mut self.in_list, within),
        };
        assert!(list.0.page() > 0, "a page");
        assert!(list.0.count() < 1 << 20, "a list's lines");
        list
    }
}

/// The boxes' layouts, from `dbuicontrols` (form 24).
fn places(root: &Path) -> std::collections::BTreeMap<u32, view::layout::Layout> {
    use db::generated::dbuicontrols::{RECORD_BYTES, Row};
    let bytes = std::fs::read(root.join("game/data/db/dbuicontrols.dat")).unwrap_or_default();
    let mut found = std::collections::BTreeMap::new();
    let Ok(table) = db::Table::parse(&bytes, RECORD_BYTES) else { return found };
    let labels = STAND_INS.map(|(label, _)| label);
    for position in BOXES.map(|(p, _)| p).into_iter().chain(labels) {
        let Some(row) = table.record(position).and_then(Row::new) else { continue };
        if row.form_id() == FORM {
            found.insert(position, crate::hud::layout_of_control(&row));
        }
    }
    assert!(found.len() <= BOXES.len() + STAND_INS.len(), "the boxes and labels at most");
    assert!(labels.iter().all(|l| BOXES.iter().all(|(b, _)| b != l)), "labels are no boxes");
    found
}

/// Where box `position` lies on a `width × height` screen.
fn place(
    screen: &Screen,
    position: u32,
    (width, height): (u32, u32),
) -> Option<view::layout::Rectangle> {
    let layout = screen.places.get(&position)?;
    #[allow(clippy::cast_precision_loss, reason = "small frames")]
    let whole =
        view::layout::Rectangle { left: 0.0, top: 0.0, right: width as f32, bottom: height as f32 };
    let found = layout.pixels(&whole, false);
    assert!(found.right >= found.left, "a box with a width");
    assert!(found.bottom >= found.top, "a box with a height");
    Some(found)
}

/// A frame's typing: a left click on a box gives it the keys; characters and Backspace edit
/// the box that has them.
pub fn type_into(
    screen: &mut Screen,
    _form: &crate::hud::Hud,
    events: &[platform::Event],
    size: (u32, u32),
) {
    for event in events {
        match *event {
            platform::Event::MouseUp { button: platform::Button::Left, x, y } => {
                #[allow(clippy::cast_precision_loss, reason = "pixels")]
                let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
                let unlocked = screen.draft.unlocked();
                let hit =
                    BOXES.iter().map(|(p, _)| *p).filter(|p| unlocked || *p == PASSWORD_BOX).find(
                        |p| {
                            place(screen, *p, size).is_some_and(|r| {
                                px >= r.left && px < r.right && py >= r.top && py < r.bottom
                            })
                        },
                    );
                if hit.is_some() {
                    screen.focus = hit;
                }
            }
            platform::Event::Text(c) => {
                if let Some(text_box) = screen.focus.and_then(|f| screen.boxes.get_mut(&f)) {
                    text_box.insert(c);
                }
            }
            platform::Event::KeyDown(platform::KEY_BACKSPACE)
            | platform::Event::KeyRepeat(platform::KEY_BACKSPACE) => {
                if let Some(text_box) = screen.focus.and_then(|f| screen.boxes.get_mut(&f)) {
                    text_box.backspace();
                }
            }
            _ => {}
        }
    }
    assert!(screen.focus.is_none_or(|f| screen.boxes.contains_key(&f)), "a box has the keys");
    assert!(screen.boxes.len() == BOXES.len(), "every box");
}

/// The boxes drawn sunken with their text, the one with the keys showing a caret.
pub fn draw_boxes(
    screen: &Screen,
    form: &crate::hud::Hud,
    size: (u32, u32),
    pixels: &mut view::interface::Canvas<'_>,
) {
    for (position, _) in BOXES {
        if position != PASSWORD_BOX && !screen.draft.unlocked() {
            continue;
        }
        if place(screen, position, size).is_none() {
            continue;
        }
        let Some(text_box) = screen.boxes.get(&position) else { continue };
        let caret = (screen.focus == Some(position)).then(|| text_box.caret());
        form.draw_edit_box(position, (text_box.text(), caret), size, pixels);
    }
    if !screen.draft.unlocked() {
        for (label, stands_for) in STAND_INS {
            let Some(place) = place(screen, label, size) else { continue };
            let text = screen.shown(stands_for);
            #[allow(clippy::cast_precision_loss, reason = "a few pixels")]
            let text_size = ((place.bottom - place.top) * 0.7).clamp(8.0, 18.0);
            form.draw_text_in(&text, (place, false), (text_size, 0x00ff_ffff), size, pixels);
        }
    }
    assert!(screen.places.len() <= BOXES.len() + STAND_INS.len(), "the boxes' places");
    assert!(size.0 > 0 && size.1 > 0, "a frame");
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A text of two pieces about colons whose first starts with a number names a string
    /// (0066338a); any other text is shown as it is.
    #[test]
    fn a_numbered_text_names_a_string() {
        assert_eq!(string_reference("1234::The Greeks"), Some(1234));
        assert_eq!(string_reference(" 12x:y"), Some(12), "as sscanf reads a number");
        assert_eq!(string_reference("1234::"), None, "one piece");
        assert_eq!(string_reference("1:2:3"), None, "three");
        assert_eq!(string_reference("Part::2"), None, "no number first");
        let nowhere = Path::new("no such folder");
        assert_eq!(translated(nowhere, "7::a".to_owned()), "7::a", "no such string");
    }

    /// A user's files with two scenarios on offer and no campaign yet.
    fn files(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("ee-ce-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let scenarios = Folders::of(&root).scenarios;
        std::fs::create_dir_all(&scenarios).unwrap();
        std::fs::create_dir_all(root.join(crate::campaigns::FOLDER)).unwrap();
        // The smallest scenario the archive takes: a blank one.
        let sides = (16, 16);
        let bytes = scenario::blank::scratch_bytes(sides.0, sides.1).unwrap() as usize;
        let mut scratch = vec![0u8; bytes];
        let mut written = vec![0u8; bytes * 2 + 4096];
        let length =
            scenario::blank::scenario(b"t", (sides, 0, 1), &|_, _| 0, &mut scratch, &mut written)
                .unwrap() as usize;
        for stem in ["alpha", "beta"] {
            std::fs::write(scenarios.join(format!("{stem}.scn")), &written[..length]).unwrap();
        }
        root
    }

    /// Without the game's strings a new campaign has no name, and the editor opens all the
    /// same: its file is then ".ssa", which is not there.
    #[test]
    fn a_nameless_campaign_opens() {
        let root = files("nameless");
        let mut screen = Screen::open(&root, &|_| String::new());
        assert_eq!(screen.draft.name, "");
        assert_eq!(screen.press(ADD), Press::Stay);
        assert!(screen.file("").ends_with(".ssa"));
        std::fs::remove_dir_all(root).unwrap();
    }

    /// The screen's buttons do what the original's do: Add puts the scenario chosen on offer
    /// into the campaign, Down moves the chosen one a place with the choice following it,
    /// Save refuses a campaign with no name (0x1bd0) and saves a named one, which the files'
    /// list then shows; New with nothing unsaved starts afresh, and a changed campaign asks
    /// first (0x1bf3), its No going on without saving; Delete deletes the chosen file.
    #[test]
    fn the_screens_buttons_edit_and_save_a_campaign() {
        let root = files("buttons");
        let mut screen = Screen::open(&root, &|id| format!("text {id:x}"));
        assert_eq!(screen.available, ["alpha", "beta"], "the scenarios on offer");
        for _ in 0..2 {
            screen.available_list.select(0);
            assert_eq!(screen.press(ADD), Press::Stay);
        }
        assert_eq!(screen.draft.scenarios, ["alpha", "beta"], "both added");
        assert!(screen.available.is_empty(), "neither still on offer");
        screen.in_list.select(0);
        screen.press(DOWN);
        assert_eq!(screen.draft.scenarios, ["beta", "alpha"], "moved down a place");
        assert_eq!(screen.in_list.selected(), Some(1), "the choice follows");
        screen.boxes.get_mut(&NAME).unwrap().clear();
        let no_name = Press::Say(Refusal::plain(crate::campaign_editor::NO_NAME));
        assert_eq!(screen.press(SAVE), Press::Saving, "\"Saving\" first");
        assert_eq!(screen.continue_save(), no_name, "no name");
        "Mine".chars().for_each(|c| {
            screen.boxes.get_mut(&NAME).unwrap().insert(c);
        });
        assert_eq!(screen.press(SAVE), Press::Saving, "\"Saving\" first");
        assert_eq!(screen.continue_save(), Press::Stay, "saved");
        assert_eq!(screen.campaigns, ["Mine"], "listed");
        assert_eq!(screen.campaign_list.selected(), Some(0), "and chosen");
        assert!(!screen.unsaved(), "nothing unsaved");
        screen.boxes.get_mut(&AUTHOR).unwrap().insert('!');
        assert!(screen.unsaved(), "a box changed");
        let asked = screen.press(NEW);
        assert_eq!(
            asked,
            Press::Ask { id: ASK_NEW, yes: SAVE_FIRST | NEW, no: WITHOUT_SAVING | NEW }
        );
        screen.press(WITHOUT_SAVING | NEW);
        assert!(screen.draft.new && screen.draft.scenarios.is_empty(), "a new campaign");
        assert_eq!(screen.choose_campaign(0), Press::Stay, "nothing unsaved to ask about");
        assert_eq!(screen.draft.name, "Mine", "opened");
        assert_eq!(screen.draft.scenarios, ["beta", "alpha"], "as saved");
        assert!(matches!(screen.press(DELETE), Press::Ask { id: ASK_DELETE, .. }));
        screen.press(WITHOUT_SAVING | DELETE);
        assert!(screen.campaigns.is_empty(), "deleted");
        let none = Press::Say(Refusal::plain(NONE_CHOSEN));
        assert_eq!(screen.press(DELETE), none, "nothing chosen");
        assert_eq!(screen.press(BACK), Press::Leave(crate::hud::MAIN_MENU_FORM), "back");
        assert_eq!(screen.press(SCENARIO_EDITOR), Press::Edit, "the editor opens");
        std::fs::remove_dir_all(root).unwrap();
    }

    /// A password locks a campaign: saved with one (encrypted in the file, so the tag is not
    /// the typed text), the campaign opens locked (group 2) until Password OK is pressed with
    /// the same text, and a wrong text leaves it locked; a campaign without one, and a new
    /// one, are unlocked.
    #[test]
    fn a_password_locks_a_saved_campaign() {
        let root = files("password");
        let mut screen = Screen::open(&root, &|id| format!("text {id:x}"));
        assert_eq!(screen.group(), UNLOCKED_GROUP, "new");
        screen.available_list.select(0);
        screen.press(ADD);
        "open".chars().for_each(|c| {
            screen.boxes.get_mut(&PASSWORD_BOX).unwrap().insert(c);
        });
        assert_eq!(screen.press(SAVE), Press::Saving);
        assert_eq!(screen.continue_save(), Press::Stay);
        let folder = root.join(crate::campaigns::FOLDER);
        let bytes = std::fs::read(folder.join(format!("{}.ssa", screen.draft.name))).unwrap();
        assert!(!bytes.windows(4).any(|w| w == b"open"), "not kept as typed");
        assert_eq!(Draft::load(&bytes).unwrap().password, "open", "read back");
        assert_eq!(screen.group(), UNLOCKED_GROUP, "entered");
        screen.start_new();
        assert_eq!(screen.open_line(0), Press::Stay, "opened");
        assert_eq!(screen.group(), LOCKED_GROUP, "a password, none entered");
        assert_eq!(screen.press(SAVE), Press::Stay, "no saving while locked");
        for c in "shut".chars() {
            screen.boxes.get_mut(&PASSWORD_BOX).unwrap().insert(c);
        }
        screen.press(PASSWORD_OK);
        assert_eq!(screen.group(), LOCKED_GROUP, "a wrong one");
        screen.boxes.get_mut(&PASSWORD_BOX).unwrap().clear();
        "open".chars().for_each(|c| {
            screen.boxes.get_mut(&PASSWORD_BOX).unwrap().insert(c);
        });
        screen.press(PASSWORD_OK);
        assert_eq!(screen.group(), UNLOCKED_GROUP, "the right one");
        std::fs::remove_dir_all(root).unwrap();
    }

    /// A campaign named `name` of scenario `stem`, saved on `screen`.
    fn saved(screen: &mut Screen, name: &str, stem: &str) {
        screen.start_new();
        let line = screen.available.iter().position(|s| s == stem).unwrap();
        screen.available_list.select(u32::try_from(line).unwrap());
        screen.press(ADD);
        let text = screen.boxes.get_mut(&NAME).unwrap();
        text.clear();
        name.chars().for_each(|c| {
            text.insert(c);
        });
        assert_eq!(screen.continue_save(), Press::Stay, "saved");
    }

    /// `EECampaignEditorBehavior::Delete` (0067458a): a campaign file that cannot be deleted is
    /// said so (0x1bd7), the list, the choice and the campaign kept, where the port once stopped
    /// on an assertion. A file that goes takes its line along and the next one opens.
    #[test]
    fn a_campaign_file_that_cannot_be_deleted_stays() {
        let root = files("undeleted");
        let mut screen = Screen::open(&root, &|id| format!("text {id:x}"));
        saved(&mut screen, "One", "alpha");
        saved(&mut screen, "Two", "beta");
        assert_eq!(screen.open_line(0), Press::Stay);
        // Nothing deletes a folder as a file, which stands for a file another program holds.
        let path = root.join(crate::campaigns::FOLDER).join("One.ssa");
        std::fs::remove_file(&path).unwrap();
        std::fs::create_dir(&path).unwrap();
        let kept = screen.draft.clone();
        let refused = screen.press(WITHOUT_SAVING | DELETE);
        assert_eq!(refused, Press::Say(Refusal::plain(0x1bd7)));
        assert_eq!(screen.campaigns, ["One", "Two"], "both listed");
        assert_eq!(screen.campaign_list.selected(), Some(0), "still chosen");
        assert_eq!(screen.draft, kept, "untouched");
        std::fs::remove_dir(&path).unwrap();
        std::fs::write(&path, b"not an archive").unwrap();
        assert_eq!(screen.press(WITHOUT_SAVING | DELETE), Press::Stay);
        assert_eq!(screen.campaigns, ["Two"], "gone");
        assert_eq!(screen.draft.name, "Two", "the next opened");
        std::fs::remove_dir_all(root).unwrap();
    }

    /// `OpenCampaignArchive_00672f9f` with its flag, as the editor opens a campaign: no archive
    /// is 0x1bf0, and a listed scenario that is not on the disk 0x1bfb with its name, each with
    /// a new campaign after. The shipped campaigns are not listed at all.
    #[test]
    fn a_campaign_that_does_not_open_says_why() {
        let root = files("refused");
        let folder = root.join(crate::campaigns::FOLDER);
        let mut screen = Screen::open(&root, &|id| format!("text {id:x}"));
        saved(&mut screen, "One", "alpha");
        std::fs::write(folder.join("Bad.ssa"), b"not an archive").unwrap();
        std::fs::write(folder.join("EETheGreeks.ssa"), b"not an archive").unwrap();
        let mut screen = Screen::open(&root, &|id| format!("text {id:x}"));
        assert_eq!(screen.campaigns, ["Bad", "One"], "the game's own left out");
        assert_eq!(screen.open_line(0), Press::Say(Refusal::plain(0x1bf0)));
        assert!(screen.draft.new, "a new campaign");
        std::fs::remove_file(Folders::of(&root).scenarios.join("alpha.scn")).unwrap();
        let Press::Say(refusal) = screen.open_line(1) else { panic!("refused") };
        assert_eq!(refusal.text(&|id| format!("{id:x} %s.")), "1bfb alpha.scn.");
        assert!(screen.draft.new && screen.draft.scenarios.is_empty(), "a new campaign");
        std::fs::remove_dir_all(root).unwrap();
    }

    /// `ScanCampaignAndScenarioFiles_0067483e`: opening a campaign says which of its scenarios
    /// differs from the folder's (0x7c67, by the sum of the bytes), leaves the campaign's own
    /// off the offer, and a scenario taken out goes back on it in order. A campaign of empty
    /// texts still opens, and a password does not stay entered across an opening (00675108).
    #[test]
    fn opening_a_campaign_compares_its_scenarios() {
        let root = files("differs");
        let mut screen = Screen::open(&root, &|id| format!("text {id:x}"));
        for position in [AUTHOR, EMAIL, DESCRIPTION] {
            screen.boxes.get_mut(&position).unwrap().clear();
        }
        screen.read_boxes();
        screen.refresh();
        screen.available_list.select(0);
        screen.press(ADD);
        assert_eq!(screen.continue_save(), Press::Stay, "saved");
        let loose = Folders::of(&root).scenarios.join("alpha.scn");
        let mut bytes = std::fs::read(&loose).unwrap();
        bytes.push(1);
        std::fs::write(&loose, bytes).unwrap();
        let name = screen.draft.name.clone();
        screen.draft.entered = "x".to_owned();
        let Press::Say(said) = screen.open_line(0) else { panic!("it differs") };
        assert_eq!((said.string, said.words), (0x7c67, vec![name, "alpha".to_owned()]));
        assert!(screen.draft.author.is_empty() && !screen.draft.new, "opened all the same");
        assert!(screen.draft.entered.is_empty(), "to be entered again");
        assert_eq!(screen.available, ["beta"], "its own not on offer");
        screen.in_list.select(0);
        screen.press(REMOVE);
        assert_eq!(screen.available, ["alpha", "beta"], "back in its place");
        std::fs::remove_dir_all(root).unwrap();
    }

    /// The background combo lists "<NONE>" and the folder's pictures, and the civilization box
    /// holds a space: both are read into the campaign, kept by its file, and shown again; the
    /// custom files list names the picture. A file saved before the one asked for moves its
    /// line, and the description alone changed asks nothing.
    #[test]
    fn the_background_and_the_civilization_are_kept() {
        let root = files("background");
        std::fs::write(Folders::of(&root).scenarios.join("Sky.jpg"), b"picture").unwrap();
        let type_name = |screen: &mut Screen, position: u32, text: &str| {
            let text_box = screen.boxes.get_mut(&position).unwrap();
            text_box.clear();
            text.chars().for_each(|c| {
                text_box.insert(c);
            });
        };
        let mut screen = Screen::open(&root, &|id| format!("text {id:x}"));
        assert_eq!(screen.pictures, ["text 4e29", "Sky.jpg"], "none, then the pictures");
        assert_eq!(screen.text(CIVILIZATION), " ", "none required");
        screen.picture = 1;
        type_name(&mut screen, CIVILIZATION, "British");
        type_name(&mut screen, NAME, "Second");
        screen.available_list.select(0);
        screen.press(ADD);
        assert_eq!((screen.picture, screen.text(NAME).as_str()), (1, "Second"), "typing stays");
        assert_eq!(screen.continue_save(), Press::Stay, "saved");
        assert_eq!(screen.assets, ["scenarios\\sky.jpg"], "the picture goes with it");
        screen.start_new();
        assert_eq!((screen.picture, screen.assets.len()), (0, 0), "a new campaign has none");
        type_name(&mut screen, DESCRIPTION, "changed");
        assert!(!screen.unsaved(), "the original does not look at the description");
        type_name(&mut screen, NAME, "First");
        screen.available_list.select(0);
        screen.press(ADD);
        let Press::Ask { yes, .. } = screen.choose_campaign(0) else { panic!("asks") };
        assert_eq!(screen.press(yes), Press::Stay, "saved, then opened");
        assert_eq!(screen.campaigns, ["First", "Second"], "both listed");
        assert_eq!((screen.draft.name.as_str(), screen.picture), ("Second", 1), "the one asked");
        assert_eq!(screen.text(CIVILIZATION), "British", "kept");
        std::fs::remove_dir_all(root).unwrap();
    }
}
