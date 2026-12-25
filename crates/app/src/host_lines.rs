//! What the chat log says when a game over the network loses its host, in the original's words:
//!
//! - every silent 10 s of the host's, "The host is not responding - please wait...  (65 seconds)"
//!   with the seconds left before it counts as lost (`EEClient::virtual_22` 004b1168: string
//!   0x779d, `"  (%d "`, 0x76ab and `")"`; `lockstep::original_guest_migration::Silence`);
//! - once lost, the same without the seconds (`EEClient::HandleConnectionLost` 004b0b74);
//! - after the election (`EEAServerMigration::Execute` 0040529a), "The host 'NAME' is gone!"
//!   (0x7790), then "You are being promoted to host..." (0x7792) on the new host's screen or
//!   "Attempting to connect to the new host 'NAME'..." (0x7793) on the others'.
//!
//! A shared save says "Saving game as 'NAME' ..." (0x77c5, `EEMLoadOrSaveGame::Execute`
//! 004b876d). Without the language DLL the port's own words stand in.

use lockstep::original_migration::{
    STRING_HOST_LOST, STRING_MIGRATING, STRING_NEW_HOST, STRING_NOW_HOSTING,
};

/// "seconds".
pub const SECONDS: u32 = 0x76ab;
/// The shared save's line.
pub const SAVING: u32 = 0x77c5;

/// What the host's lag report says when it resent a tick (`ShowLagStatus` 0066218b on the game
/// form, `AddChatLogEntry_00661f79`).
pub const LAGGING: u32 = 0x778e;

/// A joiner's game ended before it began: the host is gone (`HandleConnectionLost` 004b0b74 with
/// no game under way, and a 0x23 with result 7), or removed this person (result 5).
pub const HOST_GONE: u32 = 0x271b;
pub const REMOVED: u32 = 0x2717;

/// The strings as read from the language DLL (empty when it could not be read).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Lines {
    silent: String,
    seconds: String,
    gone: String,
    promoted: String,
    connecting: String,
    saving: String,
    lagging: String,
    host_gone: String,
    removed: String,
}

/// `read` filled with `name`, or `words` when there is no string.
fn said(read: &str, name: &str, words: String) -> String {
    let line = if read.is_empty() { words } else { read.replacen("%s", name, 1) };
    assert!(!line.is_empty(), "something said");
    assert!(read.is_empty() || !read.contains("%s") || line.contains(name), "the name went in");
    line
}

impl Lines {
    /// The strings from the language DLL's bytes, if any.
    pub fn read(dll: Option<&[u8]>) -> Lines {
        let read = |id| crate::message_box::string(dll, id);
        let lines = Lines {
            silent: read(STRING_HOST_LOST),
            seconds: read(SECONDS),
            gone: read(STRING_MIGRATING),
            promoted: read(STRING_NOW_HOSTING),
            connecting: read(STRING_NEW_HOST),
            saving: read(SAVING),
            lagging: read(LAGGING),
            host_gone: read(HOST_GONE),
            removed: read(REMOVED),
        };
        assert!(dll.is_some() || lines == Lines::default(), "words come from the DLL");
        assert!(lines.seconds.chars().count() < 64, "a word");
        lines
    }

    /// The host has sent nothing: `left_ms` before it is lost, or none once it is.
    pub fn of_silence(&self, left_ms: Option<u32>) -> String {
        let words = "The host is not responding.".to_owned();
        let line = said(&self.silent, "", words);
        let Some(left) = left_ms else { return line };
        let seconds = if self.seconds.is_empty() { "seconds" } else { &self.seconds };
        let line = format!("{line}  ({} {seconds})", left / 1000);
        assert!(line.ends_with(')'), "the time in parentheses");
        assert!(left < 1_000_000, "a short wait");
        line
    }

    /// The host `lost` (none when its player is not known) is gone and `host` was elected,
    /// `own` when it is the person.
    pub fn of_election(&self, lost: Option<&str>, host: &str, own: bool) -> Vec<String> {
        let mut lines = Vec::with_capacity(2);
        if let Some(lost) = lost {
            lines.push(said(&self.gone, lost, format!("The host {lost} was lost.")));
        }
        lines.push(if own {
            said(&self.promoted, "", "You now host the game.".to_owned())
        } else {
            said(&self.connecting, host, format!("{host} now hosts the game."))
        });
        assert!(!lines.is_empty(), "the new host at least");
        assert!(lines.len() <= 2, "two lines");
        lines
    }

    /// What a game ended before it began says (`Note::Dismissed`): nothing for string 0.
    pub fn of_dismissal(&self, string: u32) -> Option<String> {
        let said = match string {
            0 => return None,
            REMOVED => said(&self.removed, "", "The host removed you from the game.".to_owned()),
            _ => said(&self.host_gone, "", "The connection to the host was lost.".to_owned()),
        };
        assert!(!said.is_empty(), "words for it");
        assert!(string != 0, "silent");
        Some(said)
    }

    /// The host resent a tick to a player who lags.
    pub fn of_lag(&self) -> String {
        said(&self.lagging, "", "The network is slow: waiting for a player.".to_owned())
    }

    /// A shared save under `name`.
    pub fn of_save(&self, name: &str) -> String {
        said(&self.saving, name, format!("The game is saved as {name}."))
    }
}

#[cfg(test)]
mod tests {
    use super::Lines;

    /// The lines read the user's language DLL as the original puts them together; without it
    /// the port's words stand in.
    #[test]
    fn a_lost_host_is_told_in_the_originals_words() {
        let fallback = Lines::read(None);
        assert_eq!(fallback.of_silence(Some(65_000)), "The host is not responding.  (65 seconds)");
        assert_eq!(fallback.of_election(None, "Ann", true), ["You now host the game."]);
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let Some(dll) = crate::hud::language_dll(&root) else { return };
        let lines = Lines::read(Some(&dll));
        let silent = "The host is not responding - please wait...";
        assert_eq!(lines.of_silence(None), silent);
        assert_eq!(lines.of_silence(Some(65_999)), format!("{silent}  (65 seconds)"));
        assert_eq!(
            lines.of_election(Some("Bo"), "Ann", false),
            ["The host 'Bo' is gone!", "Attempting to connect to the new host 'Ann'..."]
        );
        let own = lines.of_election(Some("Bo"), "Ann", true);
        assert!(own[1].starts_with("You are being promoted to host."), "{}", own[1]);
        assert_eq!(lines.of_save("siege"), "Saving game as 'siege' ...");
        assert_ne!(lines.of_lag(), fallback.of_lag(), "the DLL's own words");
    }
}
