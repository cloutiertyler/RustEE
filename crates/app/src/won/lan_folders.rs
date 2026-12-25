//! The lobby's folders as NeoEE draws them (`notes/neoee_host.md` 9): NeoEE's base
//! `Data\WONLobby
//! Resources`, and over it the dreXmod theme `dreXmod.config` names (`<LobbyTheme>`, `dxm` by
//! default: `Data\dxm\mods\<theme>\WONLobby Resources`). dreXmod runs the theme's
//! `_LobbyMaster.cfg`, which includes its own `_DreXmod.cfg` and then the base's master through
//! `$DefaultLobbyPath$`; any file the scripts include is the theme's when the theme has it,
//! else the base's, and a theme's file includes the base's through `$DefaultLobbyPath$` too.
//! dreXmod also defines, before the scripts run, the screen's aspect ratio, size classes and
//! language and, with its players extension on, `PlayersExtension` "10" (the theme's
//! `_drexmod.cfg` lists them) **[sure for the names, which the theme's scripts test; likely
//! for the rules, read from its comments]**.

use super::FolderFiles;
use super::build::Files;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// The prefix `$DefaultLobbyPath$` stands for: the base folder.
const BASE_MARK: &str = "*base*/";
const MASTER: &str = "_LobbyMaster.cfg";
/// The players extension's rows (`PlayerOptionsCtrl.cfg`'s `IfDefined PlayersExtension : "10"`).
pub const EXTENDED_ROWS: &str = "10";

/// The script of the room's rows, and what the port adds to it for an install without dreXmod's
/// theme: rows 9 and 10 of its own, made as the base's eight are, for a NeoEE host's room of ten
/// **[port]**. The panel hides them in a room of eight ([`super::room::RoomPanel`]). Row 10
/// starts further left by what its longer number takes, so that its boxes stand under the others'.
const ROWS_SCRIPT: &str = "PlayerOptionsCtrl.cfg";
const ADDED_ROWS: &str = "
Redefine: PlayerNum 9
Container AddedOption9 : OptionContainer { }
Redefine: PlayerNum 10
Container AddedOption10 : OptionContainer { }
Layout: AddedOption9,Below SameLeft,Option8,0,5
Layout: AddedOption10,Below SameLeft,AddedOption9,\
AddedOption9.Position.Width - AddedOption10.Position.Width,5
Add: AddedOption9,AddedOption10
";
/// How the added rows' names begin.
pub const ADDED_ROW: &str = "AddedOption";

/// The base folder and the theme over it, if any.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Folders {
    pub base: PathBuf,
    pub theme: Option<PathBuf>,
    /// dreXmod's players extension is on.
    pub extended: bool,
}

/// A `<Tag>value</Tag>` inside `section`'s first `<Section>` block of an XML text.
fn setting(text: &str, section: &str, tag: &str) -> Option<String> {
    let block =
        text.split(&format!("<{section}>")).nth(1)?.split(&format!("</{section}>")).next()?;
    let value = block.split(&format!("<{tag}>")).nth(1)?.split(&format!("</{tag}>")).next()?;
    assert!(value.len() < text.len(), "inside the text");
    Some(value.trim().to_owned())
}

impl Folders {
    /// The folders under `here`'s `game/`: NeoEE's files copied from the user's PC
    /// (`game/neoee-pc`), else an install's `Data` (base 1.13's scripts alone).
    pub fn find(here: &Path) -> Option<Folders> {
        let roots = [
            here.join("game/neoee-pc"),
            here.join("game/installed/Empire Earth/Data"),
            here.join("game/data"),
        ];
        let root = roots.iter().find(|r| r.join("WONLobby Resources").join(MASTER).exists())?;
        let base = root.join("WONLobby Resources");
        let config = [root.join("dreXmod.config"), root.join("../dreXmod.config")]
            .iter()
            .find_map(|p| std::fs::read_to_string(p).ok())
            .unwrap_or_default();
        let themed = setting(&config, "LobbyTheme", "Enabled").is_some_and(|e| e == "1");
        let name = setting(&config, "LobbyTheme", "Name").unwrap_or_else(|| "dxm".to_owned());
        let theme = root.join("dxm/mods").join(&name).join("WONLobby Resources");
        let theme = (themed && theme.join(MASTER).exists()).then_some(theme);
        let extended = theme.is_some()
            && setting(&config, "LobbyExtension", "EnablePlayersExtension")
                .is_some_and(|e| e == "1");
        assert!(base.is_dir(), "a folder");
        assert!(!extended || theme.is_some(), "dreXmod's extension comes with its theme");
        Some(Folders { base, theme, extended })
    }

    /// The master script the lobby starts from: the theme's, else the base's.
    pub fn master(&self) -> &'static str {
        MASTER
    }

    /// dreXmod's defines for a screen of `size` (`_drexmod.cfg`): the base's path, the nearer
    /// aspect ratio (16:9 or 4:3), each size class the screen reaches, and the extension.
    pub fn defines(&self, (width, height): (u32, u32)) -> BTreeMap<String, String> {
        let mut defines = BTreeMap::new();
        if self.theme.is_none() {
            return defines;
        }
        defines.insert("defaultlobbypath".to_owned(), BASE_MARK.to_owned());
        let ratio = f64::from(width) / f64::from(height.max(1));
        let wide = (ratio - 16.0 / 9.0).abs() <= (ratio - 4.0 / 3.0).abs();
        let aspect = if wide { "16x9" } else { "4x3" };
        defines.insert("lobbyaspectratio".to_owned(), aspect.to_owned());
        // The install's language (`_DreXmodFont.cfg` picks the chat's fonts by it): English,
        // the user's copy.
        defines.insert("lobbylanguage".to_owned(), "EN".to_owned());
        let classes = [
            ("lobbysizesuporeq4k", 3840, 2160),
            ("lobbysizesuporeq2k", 2560, 1440),
            ("lobbysizesuporeqfhd", 1920, 1080),
            ("lobbysizesuporeqhd", 1366, 768),
        ];
        for (name, at_least_width, at_least_height) in classes {
            if width >= at_least_width && height >= at_least_height {
                defines.insert(name.to_owned(), String::new());
            }
        }
        if self.extended {
            defines.insert("playersextension".to_owned(), EXTENDED_ROWS.to_owned());
        }
        // dreXmod's icon sets (`Icons\16` at the folder's root, `24\`, `32\`), which its
        // `<Icons><AutoDetect>1` picks by the window: NeoEE's user list at 3840 by 2160 has
        // columns of 43 (`$InGameIconWidth$+7`, the 32 set's 36 high images) before the names
        // (`original-lan-room-host.png`) **[inferred: the rule for smaller windows is not
        // read; 24 from 1920 by 1080 is a guess]**. The "width" is the images' height, as
        // dreXmod names it.
        let (size, icon_width, folder) = if width >= 3840 && height >= 2160 {
            ("32", "36", "32/")
        } else if width >= 1920 && height >= 1080 {
            ("24", "27", "24/")
        } else {
            ("16", "16", "")
        };
        for place in ["ingame", "inlobby"] {
            defines.insert(format!("{place}iconsize"), size.to_owned());
            defines.insert(format!("{place}iconwidth"), icon_width.to_owned());
            defines.insert(format!("{place}iconfolder"), folder.to_owned());
        }
        assert!(defines.contains_key("lobbyaspectratio"), "a ratio always");
        assert!(defines.len() <= 14, "dreXmod's few");
        defines
    }
}

impl Files for Folders {
    fn read(&self, path: &str) -> Option<Vec<u8>> {
        let base = FolderFiles { root: self.base.clone() };
        if let Some(rest) = path.strip_prefix(BASE_MARK) {
            return base.read(rest);
        }
        if let Some(theme) = &self.theme {
            let themed = FolderFiles { root: theme.clone() }.read(path);
            if themed.is_some() {
                return themed;
            }
        }
        let mut read = base.read(path)?;
        if self.theme.is_none() && path.eq_ignore_ascii_case(ROWS_SCRIPT) {
            read.extend(ADDED_ROWS.bytes());
        }
        assert!(!path.is_empty(), "a script's name");
        Some(read)
    }

    /// The theme's own fonts: dreXmod loads every file of `Data\dxm\mods\<theme>\fonts` (its
    /// `_DreXmodFont.cfg` says to add a custom font's file there), and the theme ships
    /// `CascadiaMono-Regular.ttf` and `CascadiaMono-Bold.ttf`, named as here.
    fn font(&self, face: &str, bold: bool) -> Option<Vec<u8>> {
        let plain = !face.is_empty() && face.chars().all(|c| c.is_alphanumeric() || c == ' ');
        let folder = self.theme.as_ref()?.parent()?.join("fonts");
        let weight = if bold { "Bold" } else { "Regular" };
        let path = folder.join(format!("{}-{weight}.ttf", face.replace(' ', "")));
        assert!(path.extension().is_some_and(|e| e == "ttf"), "a font's file");
        assert!(path.starts_with(&folder), "in the theme's folder");
        plain.then(|| std::fs::read(path).ok()).flatten()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// dreXmod's settings read from its configuration's XML, comments skipped by the block's
    /// own tags; the defines follow the screen's size.
    #[test]
    fn the_theme_and_its_defines() {
        let config = "<LobbyTheme>\n<Enabled>1</Enabled>\n<!-- 'dxm' -->\n<Name>dxm</Name>\n\
                      </LobbyTheme><LobbyExtension><EnablePlayersExtension>1\
                      </EnablePlayersExtension></LobbyExtension>";
        assert_eq!(setting(config, "LobbyTheme", "Name").as_deref(), Some("dxm"));
        assert_eq!(setting(config, "LobbyTheme", "Enabled").as_deref(), Some("1"));
        assert_eq!(
            setting(config, "LobbyExtension", "EnablePlayersExtension").as_deref(),
            Some("1")
        );
        let folders =
            Folders { base: PathBuf::from("b"), theme: Some(PathBuf::from("t")), extended: true };
        let defines = folders.defines((3840, 2160));
        assert_eq!(defines["lobbyaspectratio"], "16x9");
        assert!(
            defines.contains_key("lobbysizesuporeq4k")
                && defines.contains_key("lobbysizesuporeqhd")
        );
        assert_eq!(defines["playersextension"], "10");
        let small = folders.defines((1024, 768));
        assert_eq!(small["lobbyaspectratio"], "4x3");
        assert!(!small.contains_key("lobbysizesuporeqhd"), "1024 is under 1366");
    }
}
