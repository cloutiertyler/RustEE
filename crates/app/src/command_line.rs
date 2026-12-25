//! The original's own command line (`ParseCommandLine_00522a36`, once the engine is up): commands
//! set off by `-` or `/`, each a word told by its first letters in any case (`EEIsCommand`
//! 00522774) and the quoted texts after it, tried in the original's order: `hostgame`,
//! `joinbyip`, `update_saved_games`, `loadgame`.
//!
//! `-hostgame "PLAYER" "GAME"` (`CommandLineHostGame_005227e4`) hosts a game named GAME as
//! PLAYER, and `-joinbyip "PLAYER" "ADDRESS"` (`CommandLineJoinByIp_0052290d`) joins the game
//! at ADDRESS as PLAYER; each takes exactly its two texts, or does nothing. The port opens the
//! LAN screen for both (`--lan PLAYER` with `--lan-host GAME` or `--lan-join ADDRESS`,
//! `won::lan::LanSession::command`).
//!
//! `-loadgame "NAME.ees"` (`CommandLineLoadGame_00521f94`) opens that file of the saved games'
//! folder and starts it; a file that does not open, or a command without its name, leaves the
//! main menu. The port starts it as its `--saved-game` does.
//!
//! `-update_saved_games` rewrites old files in place, which the port reads as they are, so it
//! passes through as any other word.

use std::path::Path;

/// The word that loads a saved game.
const LOAD_GAME: &str = "loadgame";
/// The word that hosts a game.
const HOST_GAME: &str = "hostgame";
/// The word that joins a game by its address.
const JOIN_BY_IP: &str = "joinbyip";

/// What `-hostgame` or `-joinbyip` asks of the LAN screen, after the player's name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Network {
    /// Host a game of this name.
    Host(String),
    /// Join the game at this address.
    JoinByIp(String),
}

/// The port's arguments for the program's `arguments`: every `-loadgame NAME` replaced by
/// `--saved-game` with the file of that name in `folder`, or by nothing when there is none;
/// `-hostgame PLAYER GAME` by `--lan PLAYER --lan-host GAME` and `-joinbyip PLAYER ADDRESS` by
/// `--lan PLAYER --lan-join ADDRESS`, or by nothing without both texts.
pub fn translated(arguments: &[String], folder: &Path) -> Vec<String> {
    let mut kept = Vec::with_capacity(arguments.len() + 1);
    let mut at = 0;
    while let Some(word) = arguments.get(at) {
        at += 1;
        let network = [(HOST_GAME, "--lan-host"), (JOIN_BY_IP, "--lan-join")]
            .into_iter()
            .find(|(command, _)| is_command(word, command));
        if let Some((_, flag)) = network {
            // Exactly two texts follow, or the command does nothing (00522a36 tests their count).
            let texts: Vec<&String> =
                arguments[at..].iter().take_while(|w| !w.starts_with(['-', '/'])).collect();
            at += texts.len();
            if let [player, text] = texts[..] {
                kept.extend(["--lan".to_owned(), player.clone(), flag.to_owned(), text.clone()]);
            }
            continue;
        }
        if !is_command(word, LOAD_GAME) {
            kept.push(word.clone());
            continue;
        }
        let file = arguments.get(at).and_then(|name| saved_game(name, folder));
        at += 1;
        if let Some(file) = file {
            kept.extend(["--saved-game".to_owned(), file]);
        }
    }
    assert!(kept.len() <= 2 * arguments.len(), "four words for three, two for two, or none");
    assert!(!kept.iter().any(|w| is_command(w, LOAD_GAME)), "no command of the original's left");
    kept
}

/// Whether `word` is the original's `command`: one `-` or `/`, then the word in any case; what
/// follows it in the same word does not matter, as only its length is compared.
fn is_command(word: &str, command: &str) -> bool {
    let Some(rest) = word.strip_prefix(['-', '/']) else { return false };
    let start = rest.as_bytes().get(..command.len());
    let told = start.is_some_and(|s| s.eq_ignore_ascii_case(command.as_bytes()));
    assert!(!told || word.len() > command.len(), "a mark and the word");
    assert!(!told || !word.starts_with("--"), "not one of the port's switches");
    told
}

/// The path of the saved game `name` in `folder` (the folder's name with `name` after it), when
/// it is a file there; a name that leaves the folder is none.
fn saved_game(name: &str, folder: &Path) -> Option<String> {
    let leaves = name.contains(['/', '\\', ':']) || name.starts_with('.');
    if name.is_empty() || leaves {
        return None;
    }
    let file = folder.join(name);
    assert!(file.starts_with(folder), "inside the folder");
    let found = file.is_file().then(|| file.to_str().map(str::to_owned)).flatten();
    assert!(found.as_ref().is_none_or(|f| f.ends_with(name)), "the file named");
    found
}

#[cfg(test)]
mod tests {
    use super::translated;

    /// `-loadgame` with a saved game's file name starts it, in any case and after `/` too; a
    /// file that is not there, a name outside the folder or no name leaves the main menu, and
    /// the port's own arguments pass through.
    #[test]
    fn loadgame_starts_the_saved_game() {
        let folder = std::env::temp_dir().join(format!("ee-command-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let file = folder.join("My Game.ees");
        std::fs::write(&file, b"x").unwrap();
        let words = |w: &[&str]| w.iter().map(|s| (*s).to_owned()).collect::<Vec<String>>();
        let started = words(&["--saved-game", file.to_str().unwrap()]);
        assert_eq!(translated(&words(&["-loadgame", "My Game.ees"]), &folder), started);
        assert_eq!(translated(&words(&["/LoadGame", "My Game.ees"]), &folder), started);
        for none in [&["-loadgame", "Other.ees"][..], &["-loadgame", "../x"], &["-loadgame"]] {
            assert!(translated(&words(none), &folder).is_empty(), "{none:?}");
        }
        let own = words(&["--scenario", "a.scn", "--mute"]);
        assert_eq!(translated(&own, &folder), own);
        std::fs::remove_dir_all(&folder).unwrap();
    }

    /// `-hostgame` and `-joinbyip` with their two texts open the LAN screen as the player,
    /// hosting the game named or joining the address, in any case and after `/`; with one text
    /// or three they do nothing, and the words around them pass through.
    #[test]
    fn hostgame_and_joinbyip_open_the_lan_screen() {
        let folder = std::path::Path::new("no-such-folder");
        let words = |w: &[&str]| w.iter().map(|s| (*s).to_owned()).collect::<Vec<String>>();
        let host = words(&["-hostgame", "Tyler", "Tyler's game"]);
        let hosted = words(&["--lan", "Tyler", "--lan-host", "Tyler's game"]);
        assert_eq!(translated(&host, folder), hosted);
        let join = words(&["/JoinByIP", "Al", "192.168.1.20", "--mute"]);
        let joined = words(&["--lan", "Al", "--lan-join", "192.168.1.20", "--mute"]);
        assert_eq!(translated(&join, folder), joined);
        for none in [&["-hostgame", "Tyler"][..], &["-joinbyip", "Al", "a", "b"], &["-joinbyip"]] {
            assert!(translated(&words(none), folder).is_empty(), "{none:?}");
        }
        let own = words(&["-update_saved_games", "--mute"]);
        assert_eq!(translated(&own, folder), own);
    }
}
