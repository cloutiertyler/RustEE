//! The room's chat: lines to everyone, to the team (the Team Chat tab, `GameStagingTabs.cfg`)
//! and to one person (`/w`, `/r`), emotes (`/e`) and the people ignored (`/ignore`), and how
//! each shows (`ChatCtrl`'s strings; the relay rules are the host's, 007cd2e0). A LAN room
//! reads no other command (the lobby's `Help/Chat.html`).

use lockstep::original_won::{CHAT_TEAM, CHAT_WHISPER};

use super::super::{controls, dialogs};
use super::{LanSession, Network};

/// The words that begin a whisper and a reply (`ChatCommandLogic`'s `Whisper` and `Reply`).
const WHISPER_WORDS: [&str; 4] = ["w", "whisper", "t", "tell"];
const REPLY_WORDS: [&str; 2] = ["r", "reply"];
const EMOTE_WORDS: [&str; 4] = ["e", "em", "me", "emote"];
const IGNORE_WORDS: [&str; 2] = ["i", "ignore"];
/// The chat flag of an emote (007ce1d0: a typed command of kind 3 is sent with 2).
const CHAT_EMOTE: u16 = 2;
/// The host's client id.
const HOST_ID: u16 = 1;

/// What a typed line asks for.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Typed<'a> {
    /// A line as it stands.
    Line(&'a str),
    /// `/w name message`, the name in quotes when it has spaces.
    Whisper(&'a str, &'a str),
    /// `/r message`, to whoever whispered last.
    Reply(&'a str),
    /// `/e action`.
    Emote(&'a str),
    /// `/ignore name`, or with no name the list.
    Ignore(&'a str),
}

/// Reads a typed line. A command with nothing to say asks for nothing: an empty line.
pub(super) fn read(text: &str) -> Typed<'_> {
    let Some((word, rest)) = text.strip_prefix('/').map(|c| c.split_once(' ').unwrap_or((c, "")))
    else {
        return Typed::Line(text);
    };
    let rest = rest.trim_start();
    let typed = if WHISPER_WORDS.iter().any(|w| word.eq_ignore_ascii_case(w)) {
        let quoted = rest.strip_prefix('"').and_then(|r| r.split_once('"'));
        let (name, message) = quoted.unwrap_or_else(|| rest.split_once(' ').unwrap_or((rest, "")));
        Typed::Whisper(name, message.trim_start())
    } else if REPLY_WORDS.iter().any(|w| word.eq_ignore_ascii_case(w)) {
        Typed::Reply(rest)
    } else if EMOTE_WORDS.iter().any(|w| word.eq_ignore_ascii_case(w)) {
        Typed::Emote(rest)
    } else if IGNORE_WORDS.iter().any(|w| word.eq_ignore_ascii_case(w)) {
        let quoted = rest.strip_prefix('"').and_then(|r| r.split_once('"'));
        Typed::Ignore(quoted.map_or_else(|| rest.trim_end(), |q| q.0))
    } else {
        Typed::Line(text)
    };
    assert!(!matches!(typed, Typed::Line(line) if line != text), "a line is left as typed");
    assert!(!matches!(typed, Typed::Whisper(name, _) if name.len() > text.len()), "a part");
    typed
}

/// The client `name` means among `people`: the one of exactly that name, else the only one
/// whose name begins with it, in any case of letters **[likely: from the two errors'
/// words]**. Otherwise the error's string key.
pub(super) fn find(people: &[(u16, String)], name: &str) -> Result<u16, &'static str> {
    let wanted = name.to_lowercase();
    let exact = people.iter().find(|p| p.1.to_lowercase() == wanted);
    let mut begun = people.iter().filter(|p| p.1.to_lowercase().starts_with(&wanted));
    let found = match (exact, begun.next(), begun.next()) {
        _ if wanted.is_empty() => Err("ClientNotFound"),
        (Some(person), ..) | (None, Some(person), None) => Ok(person.0),
        (None, None, _) => Err("ClientNotFound"),
        (None, Some(_), Some(_)) => Err("ClientAmbiguous"),
    };
    assert!(found.is_err() || !people.is_empty(), "somebody found among somebody");
    assert!(found.is_ok_and(|id| people.iter().any(|p| p.0 == id)) || found.is_err(), "listed");
    found
}

/// What a person typed or is named, so the chat's colour marks in it stay text.
fn plain(text: &str) -> String {
    let plain = text.replace('<', &format!("<{}", controls::MARKUP));
    assert!(plain.len() >= text.len(), "nothing lost");
    assert!(!plain.contains("<c"), "no mark");
    plain
}

impl LanSession {
    /// This player's client id, and everyone's ids and names.
    fn people(&self) -> (u16, Vec<(u16, String)>) {
        let (own, people): (u16, Vec<_>) = match &self.network {
            Network::Hosting(lobby) => {
                let name = |id| (id, lobby.host.client(id).map(|c| lan::narrow(c.0)));
                let named = lobby.host.client_ids().map(name);
                (HOST_ID, named.map(|(id, n)| (id, n.unwrap_or_default())).collect())
            }
            Network::Joined { lobby, guest, .. } => {
                (guest.ids().1, lobby.names.iter().map(|(id, n)| (*id, n.clone())).collect())
            }
            Network::Idle | Network::Browsing(_) | Network::Connecting(_) => (0, Vec::new()),
        };
        assert!(people.len() <= 64, "a room's clients");
        assert!(own != 0 || people.is_empty(), "in a room");
        (own, people)
    }

    /// Sends what was typed: `team` from the Team Chat tab.
    pub(super) fn say_typed(&mut self, text: &str, team: bool) {
        assert!(self.chat.len() <= super::CHAT_LINES_MAX, "bounded");
        let to_team = if team { CHAT_TEAM } else { 0 };
        let (flags, message, target) = match read(text) {
            Typed::Line(line) => (to_team, line, 0),
            Typed::Emote(action) => (CHAT_EMOTE | to_team, action, 0),
            Typed::Ignore(name) => {
                self.ignore(name);
                return;
            }
            Typed::Whisper(name, message) => match find(&self.people().1, name) {
                Ok(target) => (CHAT_WHISPER, message, target),
                Err(key) => {
                    self.not_found(key, name);
                    return;
                }
            },
            Typed::Reply(message) => {
                let people = self.people().1;
                let to = people.iter().find(|p| Some(&p.1) == self.whisperer.as_ref());
                let Some(to) = to else { return };
                (CHAT_WHISPER, message, to.0)
            }
        };
        if message.is_empty() {
            return;
        }
        let wide = lan::wide(message);
        // A joiner's line comes back as the relay; the host's own is shown if it is among
        // those the line is for.
        let own = match &mut self.network {
            Network::Hosting(lobby) => lobby
                .control(|host, out| host.say(flags, &wide, target, out))
                .is_ok_and(|heard| heard),
            Network::Joined { lobby, guest, .. } => {
                let sent = guest.chat(flags, &wide, target, lobby.as_mut());
                assert!(sent.is_ok() || message.len() > 512, "a typed line fits a frame");
                false
            }
            Network::Idle | Network::Browsing(_) | Network::Connecting(_) => false,
        };
        if own {
            let text = message.to_owned();
            self.hear(&lan::Line { sender: HOST_ID, flags, target, text });
        }
        assert!(flags & !(CHAT_WHISPER | CHAT_TEAM | CHAT_EMOTE) == 0, "the kinds sent");
    }

    /// Says why `name` means nobody here (`RoutingLogic`'s `key`).
    fn not_found(&mut self, key: &str, name: &str) {
        assert!(key.starts_with("Client"), "one of the two");
        let words = dialogs::scoped(&self.build, "RoutingLogic", key);
        self.note(&words.replace("<s1>", &plain(name)));
        assert!(!self.chat.is_empty(), "said");
    }

    /// `/ignore`: with a name, ignores that person or stops (the lobby says nothing; the user
    /// list shows the icon); with none, lists the names ignored (`ChatCtrl`'s `IgnoreList`,
    /// parted by commas **[likely]**).
    fn ignore(&mut self, name: &str) {
        if name.is_empty() {
            let listed: Vec<&str> = self.options.ignored.iter().map(String::as_str).collect();
            let template = dialogs::scoped(&self.build, "ChatCtrl", "IgnoreList");
            let shown = template.replace("<s1>", &plain(&listed.join(", ")));
            self.markup(&shown);
            return;
        }
        let people = self.people().1;
        match find(&people, name) {
            Ok(id) => {
                let found = people.iter().find(|p| p.0 == id).map_or("", |p| p.1.as_str());
                self.options.toggle_ignore(found);
                self.save_options();
            }
            Err(key) => self.not_found(key, name),
        }
        assert!(self.options.ignored.len() <= super::super::options::IGNORED_MAX, "bounded");
    }

    /// Shows a line that reached this player.
    pub(super) fn hear(&mut self, line: &lan::Line) {
        assert!(line.sender != 0, "a client said it");
        let (own, people) = self.people();
        let name = |id: u16| people.iter().find(|p| p.0 == id).map_or("", |p| p.1.as_str());
        let (from, to) = (name(line.sender).to_owned(), name(line.target).to_owned());
        // An ignored person's lines of every kind are dropped as they arrive (007cd520).
        if self.options.ignores(&from) {
            return;
        }
        let team = line.flags & CHAT_TEAM != 0;
        let key = if line.flags & CHAT_WHISPER != 0 {
            match (line.sender == own, line.target == own) {
                (true, true) => Some("YouWhisperToYourself"),
                (true, false) => Some("YouWhisper"),
                (false, _) => {
                    self.whisperer = Some(from.clone());
                    Some("SomeoneWhispersToYou")
                }
            }
        } else if line.flags & CHAT_EMOTE != 0 {
            Some(if team { "TeamEmote" } else { "Emote" })
        } else {
            team.then_some("TeamChat")
        };
        let Some(key) = key else {
            self.line(&from, &line.text);
            return;
        };
        let template = dialogs::scoped(&self.build, "ChatCtrl", key);
        let shown = template
            .replace("<l1>", &plain(&from))
            .replace("<l2>", &plain(&to))
            .replace("<s1>", &plain(&line.text));
        self.markup(&shown);
        // The Team Chat tab keeps the team's lines alone **[likely]**.
        if key == "TeamChat" || key == "TeamEmote" {
            if self.team_chat.len() >= super::CHAT_LINES_MAX {
                self.team_chat.remove(0);
            }
            self.team_chat.push(format!("{}{shown}", controls::MARKUP));
        }
        assert!(self.team_chat.len() <= super::CHAT_LINES_MAX, "bounded");
    }
}

#[cfg(test)]
mod tests {
    use super::{Typed, find, plain, read};
    use crate::won::controls::colour_runs;

    /// The slash commands as `WhisperHelp` and `ReplyHelp` give them, and lines that are not
    /// commands.
    #[test]
    fn a_typed_line_is_read_as_the_lobby_reads_it() {
        assert_eq!(read("hello /w"), Typed::Line("hello /w"));
        assert_eq!(read("/w Al are you there"), Typed::Whisper("Al", "are you there"));
        assert_eq!(read("/TELL \"Al Bo\" hi"), Typed::Whisper("Al Bo", "hi"));
        assert_eq!(read("/t Al"), Typed::Whisper("Al", ""));
        assert_eq!(read("/reply yes"), Typed::Reply("yes"));
        assert_eq!(read("/team"), Typed::Line("/team"));
        assert_eq!(read("/e waves"), Typed::Emote("waves"));
        assert_eq!(read("/ME waves at Al"), Typed::Emote("waves at Al"));
        assert_eq!(read("/ignore \"Al Bo\""), Typed::Ignore("Al Bo"));
        assert_eq!(read("/i Al"), Typed::Ignore("Al"));
        assert_eq!(read("/ignore"), Typed::Ignore(""));
    }

    /// A name is matched whole first, then by a beginning only one has; typed marks stay text.
    #[test]
    fn a_whisper_finds_its_person() {
        let people = [(1, "Al".to_owned()), (2, "Alan".to_owned()), (3, "Bo".to_owned())];
        assert_eq!(find(&people, "al"), Ok(1));
        assert_eq!(find(&people, "ala"), Ok(2));
        assert_eq!(find(&people, "b"), Ok(3));
        assert_eq!(find(&people, "a"), Err("ClientAmbiguous"));
        assert_eq!(find(&people, "Cy"), Err("ClientNotFound"));
        assert_eq!(find(&people, ""), Err("ClientNotFound"));
        let shown: String = colour_runs(&plain("<c6>x"), 0).iter().map(|r| r.0.as_str()).collect();
        assert_eq!(shown, "<c6>x", "no colour taken from what was typed");
    }
}
