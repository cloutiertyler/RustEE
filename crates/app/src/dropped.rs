//! What a removal from a game over the network tells the person, in the original's words
//! (`EEServer::OnPlayerDropped` 004c34ad on the host, `EEClient::OnPlayerDropped` 004b02fc on a
//! client):
//!
//! - another player's removal is a chat log line under "--GAME--" (`Language.dll` 0x7c45), white,
//!   for twice a chat line's time (`dbworld` row 25 doubled): "Player '%s' is out-of-synch..."
//!   (0x7bdc) when it was out of sync, else "Player '%s' has dropped out of the game!" (0x7794),
//!   with the player's name;
//! - on a client, the host's removal for being out of sync is "Host '%s' is out-of-synch..."
//!   (0x7bdd) with the host's name, before the migration; any other removal of the host says
//!   nothing here (the connection's loss does);
//! - the person's own removal is a message box with OK, after which the game ends: "You are
//!   out-of-synch..." (0x7bde) or "You have been booted due to internet lag..." (0x7bdf); when
//!   the person was leaving anyway (the removal's exiting flag) nothing shows;
//! - unless exiting, everyone plays `Booted.wav`, or `OutOfSynch.wav` for being out of sync
//!   (`crate::interface_sounds::removal_sound`).
//!
//! The DLL's strings are read once when a game over the network starts; without them the port's
//! own words stand in ([`removal_message`]).

use lockstep::wire::Removal;

/// The strings, in `Language.dll`.
pub const DROPPED: u32 = 0x7794;
pub const OUT_OF_SYNC: u32 = 0x7bdc;
pub const HOST_OUT_OF_SYNC: u32 = 0x7bdd;
pub const OWN_OUT_OF_SYNC: u32 = 0x7bde;
pub const OWN_BOOTED: u32 = 0x7bdf;
pub const TAG: u32 = 0x7c45;
/// What "--GAME--" stands in for without the DLL.
const TAG_DEFAULT: &str = "--GAME--";

/// The removal strings as read from the language DLL (empty when it could not be read).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Lines {
    dropped: String,
    out_of_sync: String,
    host_out_of_sync: String,
    own_out_of_sync: String,
    own_booted: String,
    tag: String,
    ok: String,
    /// The lines of a lost host and a shared save, read with them.
    pub host: crate::host_lines::Lines,
}

/// `template` with its first `%s` replaced by `name`, as `sprintf` fills it; a template without
/// one is kept.
fn filled(template: &str, name: &str) -> String {
    let line = template.replacen("%s", name, 1);
    assert!(line.len() + 2 >= template.len(), "at most the two characters of %s gone");
    assert!(!template.contains("%s") || line.contains(name), "the name went in");
    line
}

impl Lines {
    /// The strings from the language DLL's bytes, if any.
    pub fn read(dll: Option<&[u8]>) -> Lines {
        let read = |id| crate::message_box::string(dll, id);
        let lines = Lines {
            dropped: read(DROPPED),
            out_of_sync: read(OUT_OF_SYNC),
            host_out_of_sync: read(HOST_OUT_OF_SYNC),
            own_out_of_sync: read(OWN_OUT_OF_SYNC),
            own_booted: read(OWN_BOOTED),
            tag: read(TAG),
            ok: read(crate::message_box::OK_STRING),
            host: crate::host_lines::Lines::read(dll),
        };
        assert!(dll.is_some() || lines == Lines::default(), "words come from the DLL");
        assert!(lines.tag.chars().count() < 64, "a short tag");
        lines
    }

    /// The speaker a removal's line shows under ("--GAME--").
    pub fn tag(&self) -> &str {
        let tag = if self.tag.is_empty() { TAG_DEFAULT } else { &self.tag };
        assert!(!tag.is_empty(), "a speaker");
        tag
    }

    /// Another player's removal, named `name`: 0x7bdc out of sync, else 0x7794.
    pub fn of_player(&self, name: &str, reason: Removal) -> String {
        let template = if reason == Removal::OutOfSync { &self.out_of_sync } else { &self.dropped };
        let line = if template.is_empty() {
            removal_message(Some(name), reason)
        } else {
            filled(template, name)
        };
        assert!(!line.is_empty(), "something said");
        assert!(line.contains(name) || name.is_empty() || !template.contains("%s"));
        line
    }

    /// On a client, the host `name` removed for being out of sync (0x7bdd).
    pub fn of_host(&self, name: &str) -> String {
        let line = if self.host_out_of_sync.is_empty() {
            removal_message(Some(name), Removal::OutOfSync)
        } else {
            filled(&self.host_out_of_sync, name)
        };
        assert!(!line.is_empty(), "something said");
        assert!(line.contains(name) || name.is_empty() || !self.host_out_of_sync.contains("%s"));
        line
    }

    /// The message box the person's own removal shows: `text` with OK
    /// (`ShowLobbyRefusalMessage_0065c6a9`, whose OK ends the game).
    pub fn message_box(&self, text: String) -> crate::message_box::MessageBox {
        let mut shown = crate::message_box::MessageBox::message(None, text, true);
        shown.labels[0] = Some(self.ok.clone());
        assert!(shown.labels[0].is_some(), "with OK");
        assert!(!shown.text.is_empty(), "something said");
        shown
    }

    /// The person's own removal's message (0x7bde out of sync, else 0x7bdf), none when the
    /// person was leaving anyway.
    pub fn of_person(&self, reason: Removal) -> Option<String> {
        let template = match reason {
            Removal::Left => return None,
            Removal::OutOfSync => &self.own_out_of_sync,
            Removal::Lost | Removal::Lagging | Removal::Absent | Removal::Kicked => {
                &self.own_booted
            }
        };
        let line =
            if template.is_empty() { removal_message(None, reason) } else { template.clone() };
        assert!(!line.is_empty(), "something said");
        assert!(reason != Removal::Left, "leaving says nothing");
        Some(line)
    }
}

/// What the person is told of a removal: of `name`, or of the person when `None`, in the port's
/// own words, where the language DLL's strings are missing.
fn removal_message(name: Option<&str>, reason: Removal) -> String {
    let message = match (name, reason) {
        (Some(name), Removal::Left) => format!("{name} left the game."),
        (Some(name), Removal::Lost) => format!("{name} was disconnected."),
        (Some(name), Removal::OutOfSync) => format!("{name} is out of sync and was removed."),
        (Some(name), Removal::Lagging) => format!("{name} was removed for lagging."),
        (Some(name), Removal::Absent) => format!("{name} did not arrive for the start."),
        (None, Removal::Left) => "You left the game.".to_owned(),
        (None, Removal::Lost) => "You were disconnected.".to_owned(),
        (None, Removal::OutOfSync) => "You are out of sync and were removed.".to_owned(),
        (None, Removal::Lagging) => "You were removed for lagging.".to_owned(),
        (None, Removal::Absent) => "You did not arrive for the start.".to_owned(),
        // The original's kicked client reads "The server has removed you from the game."
        // (0x2717, `crate::won`'s `original_kick::answer`); the others see the seat open.
        (Some(name), Removal::Kicked) => format!("{name} was removed by the host."),
        (None, Removal::Kicked) => "The server has removed you from the game.".to_owned(),
    };
    assert!(message.ends_with('.'), "a sentence");
    let original = reason == Removal::Kicked;
    assert!(name.is_some() || original || message.starts_with("You"), "said to the person");
    message
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each removal reason is said of a named player and of the person themself, as a
    /// sentence, the person's in the second person.
    #[test]
    fn every_removal_has_its_wording() {
        let reasons = [
            (Removal::Left, "Ann left the game.", "You left the game."),
            (Removal::Lost, "Ann was disconnected.", "You were disconnected."),
            (
                Removal::OutOfSync,
                "Ann is out of sync and was removed.",
                "You are out of sync and were removed.",
            ),
            (Removal::Lagging, "Ann was removed for lagging.", "You were removed for lagging."),
            (
                Removal::Absent,
                "Ann did not arrive for the start.",
                "You did not arrive for the start.",
            ),
            (
                Removal::Kicked,
                "Ann was removed by the host.",
                "The server has removed you from the game.",
            ),
        ];
        for (reason, of_name, of_person) in reasons {
            assert_eq!(removal_message(Some("Ann"), reason), of_name);
            assert_eq!(removal_message(None, reason), of_person);
        }
    }

    /// Each removal reads its own string of the user's language DLL and fills the name in; the
    /// person's own leaving says nothing; without the DLL the port's words stand in.
    #[test]
    fn removals_say_the_originals_words() {
        let fallback = Lines::read(None);
        assert_eq!(fallback.tag(), "--GAME--");
        assert_eq!(fallback.of_player("Ann", Removal::Lost), "Ann was disconnected.");
        assert_eq!(fallback.of_person(Removal::Left), None);
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let Some(dll) = crate::hud::language_dll(&root) else { return };
        let lines = Lines::read(Some(&dll));
        assert_eq!(lines.tag(), "--GAME--");
        assert_eq!(
            lines.of_player("Ann", Removal::Lagging),
            "Player 'Ann' has dropped out of the game!"
        );
        assert_eq!(
            lines.of_player("Ann", Removal::Left),
            "Player 'Ann' has dropped out of the game!",
            "leaving is dropping out, for the others"
        );
        assert!(
            lines.of_player("Ann", Removal::OutOfSync).starts_with("Player 'Ann' is out-of-synch")
        );
        assert!(lines.of_host("Bo").starts_with("Host 'Bo' is out-of-synch"));
        assert!(lines.of_person(Removal::OutOfSync).unwrap().starts_with("You are out-of-synch"));
        assert!(lines.of_person(Removal::Lost).unwrap().starts_with("You have been booted"));
        assert_eq!(lines.of_person(Removal::Left), None, "exiting says nothing");
        assert_eq!(filled("a %s b %s", "X"), "a X b %s", "sprintf's first argument only");
    }
}
