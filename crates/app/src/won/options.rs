//! What the WON lobby remembers between runs (`notes/neoee_host.md` 9, "The Options
//! page"): the
//! original's `LobbyPersistentData` (constructor 00746f70, vtable 0083bb80), the object behind
//! the Options tab's controls. Its constructor and `RestoreDefaults` (007479e0) set the flags
//! below, the broadcast port 8585 (0x2189) and the ping limit 25 (0x19); a getter reads each
//! through the global instance (`FUN_00747bc0`, 0 when there is none), a setter writes it and
//! marks the object changed (`+0x7d`), and the original saves it to its user file
//! (`wonlobbypersistent.dat`, 008c33bc, written by 0074ba30).
//!
//! The port keeps it in one text file, [`PATH`], a `name=value` line a value and a `name` line a
//! person played under **[port: the original's binary file is not read]**.

/// Where the port keeps what the lobby remembers, beside its other options files.
pub const PATH: &str = "game/lobby_options.txt";

/// The ping limits the Max Ping Query combo's six entries stand for, by index (`FUN_007a9c00`:
/// an index below 1 gives 5, 1 gives 15, 2 gives 25, 3 gives 35, 4 gives 45, above that 55).
pub const PING_LIMITS: [u16; 6] = [5, 15, 25, 35, 45, 55];

/// The most names the list keeps (`FUN_00749aa0` trims a list over 0x32 = 50).
pub const NAMES_MAX: usize = 50;

/// The characters a name can have at most (`LANNameInput`'s `MaxChars: 80`).
pub const NAME_CHARS_MAX: usize = 80;

/// The most saved direct connections the port keeps **[port: the original's map has no
/// limit]**.
pub const DIRECT_MAX: usize = 64;
/// The most names the port's ignore list keeps **[port: the original's set has no bound]**.
pub const IGNORED_MAX: usize = 64;

/// The broadcast port a fresh object holds (`+0x66`, 0x2189).
pub const PORT_DEFAULT: u16 = 8585;
/// The ping limit a fresh object holds (`+0x64`, 0x19).
pub const PING_DEFAULT: u16 = 25;

/// The tab the lobby opens on by default: the LAN tab's name (`@Lan`, `CodeString` 44 of
/// `_LobbyResource.cfg`: "used in RestoreDefaults in LANLogic").
pub const TAB_DEFAULT: &str = "LAN";

/// One of the options page's check boxes, by the field it keeps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flag {
    /// `FilterDirtyWordsCheck` (`+0x54`, setter 007496d0; the Internet lobby's).
    FilterDirtyWords,
    /// `DoAutoAFKCheck` (`+0x55`, 007496f0; the Internet lobby's).
    AutoAway,
    /// `CrossPromotionCheck`, "Show Banners" (`+0x56`, 00749710).
    Banners,
    /// `LobbySoundEffectsCheck` (`+0x5c`, 007497a0).
    LobbySounds,
    /// `LobbyMusicCheck` (`+0x5d`, 00749810).
    LobbyMusic,
    /// `ChatSoundEffectsCheck` (`+0x5e`, 007497d0).
    ChatSounds,
    /// `StagingSoundEffectsCheck` (`+0x5f`, 007497f0).
    StagingSounds,
    /// `ShowConfirmationsCheck` (`+0x60`, 00749840).
    Confirmations,
    /// `AutoPingGamesCheck` (`+0x61`, 00749860; the Internet lobby's).
    AutoPing,
    /// `ShowGamesInProgressCheck` (`+0x62`, 00749880).
    GamesInProgress,
    /// `AnonymousToFriendsCheck` (`+0x63`, 007498a0; the Internet lobby's).
    Anonymous,
}

/// Every flag, in the order the object keeps them.
pub const FLAGS: [Flag; 11] = [
    Flag::FilterDirtyWords,
    Flag::AutoAway,
    Flag::Banners,
    Flag::LobbySounds,
    Flag::LobbyMusic,
    Flag::ChatSounds,
    Flag::StagingSounds,
    Flag::Confirmations,
    Flag::AutoPing,
    Flag::GamesInProgress,
    Flag::Anonymous,
];

impl Flag {
    /// The control the script names it by.
    pub fn control(self) -> &'static str {
        match self {
            Flag::FilterDirtyWords => "FilterDirtyWordsCheck",
            Flag::AutoAway => "DoAutoAFKCheck",
            Flag::Banners => "CrossPromotionCheck",
            Flag::LobbySounds => "LobbySoundEffectsCheck",
            Flag::LobbyMusic => "LobbyMusicCheck",
            Flag::ChatSounds => "ChatSoundEffectsCheck",
            Flag::StagingSounds => "StagingSoundEffectsCheck",
            Flag::Confirmations => "ShowConfirmationsCheck",
            Flag::AutoPing => "AutoPingGamesCheck",
            Flag::GamesInProgress => "ShowGamesInProgressCheck",
            Flag::Anonymous => "AnonymousToFriendsCheck",
        }
    }

    /// The key of the port's file.
    fn key(self) -> &'static str {
        self.control()
    }

    /// Its value on a fresh object (`RestoreDefaults`, 007479e0: every flag on but the last).
    pub fn default_value(self) -> bool {
        self != Flag::Anonymous
    }

    fn at(self) -> usize {
        FLAGS.iter().position(|f| *f == self).unwrap_or(0)
    }
}

/// The object's state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Options {
    flags: [bool; FLAGS.len()],
    /// The largest ping a game may show, from [`PING_LIMITS`] (`+0x64`).
    pub ping_limit: u16,
    /// The port the lobby broadcasts and listens on (`+0x66`).
    pub broadcast_port: u16,
    /// The tab the screen opens on, by its text (`+0x58`).
    pub default_tab: String,
    /// The name the person plays under (`+0x68`).
    pub name: String,
    /// The names used, with the second each was last chosen (`+0x114c`), by name.
    pub names: Vec<(String, u64)>,
    /// The Direct Connect page's saved games, each address with its name, in the address's
    /// order (the object's map at `+0x1150`, added to by `FUN_00748ab0` and taken from by
    /// `FUN_00748b30`).
    pub direct: std::collections::BTreeMap<std::net::SocketAddrV4, String>,
    /// The people whose chat is not shown, by name (the object's set at `+0x1c`, kept by
    /// `FUN_007483c0`).
    pub ignored: std::collections::BTreeSet<String>,
    /// Something changed since the last save (`+0x7d`).
    pub changed: bool,
}

impl Options {
    /// A fresh object as the constructor leaves it, playing under `name`.
    pub fn new(name: &str) -> Options {
        let mut flags = [false; FLAGS.len()];
        for flag in FLAGS {
            flags[flag.at()] = flag.default_value();
        }
        let options = Options {
            flags,
            ping_limit: PING_DEFAULT,
            broadcast_port: PORT_DEFAULT,
            default_tab: TAB_DEFAULT.to_owned(),
            name: name.to_owned(),
            names: Vec::new(),
            direct: std::collections::BTreeMap::new(),
            ignored: std::collections::BTreeSet::new(),
            changed: false,
        };
        assert!(PING_LIMITS.contains(&options.ping_limit), "a limit the combo offers");
        assert!(options.flag(Flag::LobbySounds), "sounds start on");
        options
    }

    /// A flag's value (the getters 007495b0 to 00749650).
    pub fn flag(&self, flag: Flag) -> bool {
        self.flags[flag.at()]
    }

    /// Sets a flag as its setter does: nothing changes when the value is the same.
    pub fn set_flag(&mut self, flag: Flag, value: bool) {
        if self.flags[flag.at()] != value {
            self.flags[flag.at()] = value;
            self.changed = true;
        }
        assert_eq!(self.flag(flag), value, "the value is held");
    }

    /// The combo's entry the ping limit stands for (`FUN_007aa200`: the first entry from 1 to
    /// 5 whose limit is above the value, less one; with none, the last).
    pub fn ping_index(&self) -> usize {
        let mut at = 1;
        while at < 6 && PING_LIMITS[at] <= self.ping_limit {
            at += 1;
        }
        let index = at - 1;
        assert!(index < PING_LIMITS.len(), "an entry of the combo");
        index
    }

    /// Chooses the combo's entry `index` (`FUN_007498c0` with `FUN_007a9c00`'s limit; an index
    /// past the last is the last).
    pub fn set_ping_index(&mut self, index: usize) {
        let limit = PING_LIMITS[index.min(PING_LIMITS.len() - 1)];
        if limit != self.ping_limit {
            self.ping_limit = limit;
            self.changed = true;
        }
        assert!(PING_LIMITS.contains(&self.ping_limit), "a limit the combo offers");
    }

    /// Sets the default tab by its text (`+0x58`).
    pub fn set_default_tab(&mut self, text: &str) {
        if self.default_tab != text && !text.is_empty() {
            self.default_tab = text.to_owned();
            self.changed = true;
        }
        assert!(!self.default_tab.is_empty(), "a tab is named");
    }

    /// Restore Defaults (`FUN_00749960`, which calls 007479e0): every flag, the limit, the port
    /// and the default tab go back; the names are kept (`007479e0` leaves `+0x68` and the list
    /// alone once there is one), and so are the saved games and the ignore list, which it does
    /// not touch.
    pub fn restore_defaults(&mut self) {
        let kept = (std::mem::take(&mut self.name), std::mem::take(&mut self.names));
        let lists = (std::mem::take(&mut self.direct), std::mem::take(&mut self.ignored));
        *self = Options::new(&kept.0);
        self.names = kept.1;
        (self.direct, self.ignored) = lists;
        self.changed = true;
        assert!(self.flag(Flag::Banners) && !self.flag(Flag::Anonymous), "the constructor's");
        assert_eq!(self.ping_limit, PING_DEFAULT, "back to 25");
    }

    /// Uses `name` from `now` on (`FUN_00748980`): an empty one does nothing; the list takes it
    /// with the second, and a list past [`NAMES_MAX`] drops the least recently used
    /// (`FUN_00749aa0`).
    pub fn use_name(&mut self, name: &str, now: u64) {
        let name: String = name.chars().take(NAME_CHARS_MAX).collect();
        if name.is_empty() {
            return;
        }
        self.name.clone_from(&name);
        match self.names.iter_mut().find(|n| n.0 == name) {
            Some(known) => known.1 = now,
            None => {
                self.names.push((name, now));
                self.names.sort_by(|a, b| a.0.cmp(&b.0));
            }
        }
        while self.names.len() > NAMES_MAX {
            let oldest = (0..self.names.len()).min_by_key(|&i| self.names[i].1).unwrap_or(0);
            self.names.remove(oldest);
        }
        self.changed = true;
        assert!(self.names.len() <= NAMES_MAX, "bounded");
        assert!(!self.name.is_empty(), "a name is in use");
    }

    /// Remove (`FUN_00748a30`): the name in use leaves the list, and the most recently used of
    /// those left is in use (`FUN_00749d00`; with none left, `fresh` is, as the original makes
    /// a new "Unknown" name). A name not in the list changes nothing.
    pub fn remove_name(&mut self, fresh: &str) {
        let Some(at) = self.names.iter().position(|n| n.0 == self.name) else { return };
        self.names.remove(at);
        let mut best: Option<&(String, u64)> = None;
        for entry in &self.names {
            if best.is_none_or(|b| b.1 < entry.1) {
                best = Some(entry);
            }
        }
        self.name = best.map_or_else(|| fresh.to_owned(), |b| b.0.clone());
        self.changed = true;
        assert!(self.names.iter().all(|n| !n.0.is_empty()), "no empty names");
    }

    /// Saves the game at `address` under `name`, renaming one already saved there
    /// (`FUN_00748ab0`); none past [`DIRECT_MAX`].
    pub fn save_direct(&mut self, address: std::net::SocketAddrV4, name: &str) {
        let name: String = name.chars().filter(|c| !c.is_control()).take(NAME_CHARS_MAX).collect();
        if name.is_empty() || self.direct.len() >= DIRECT_MAX && !self.direct.contains_key(&address)
        {
            return;
        }
        self.direct.insert(address, name);
        self.changed = true;
        assert!(self.direct.len() <= DIRECT_MAX, "bounded");
        assert!(self.direct.contains_key(&address), "saved");
    }

    /// Remove on the Direct Connect page (`FUN_00748b30`).
    pub fn remove_direct(&mut self, address: std::net::SocketAddrV4) {
        let kept = self.direct.len();
        self.changed |= self.direct.remove(&address).is_some();
        assert!(self.direct.len() + 1 >= kept, "one at most");
        assert!(!self.direct.contains_key(&address), "gone");
    }

    /// Whether `name`'s chat is not shown, in any case of letters.
    pub fn ignores(&self, name: &str) -> bool {
        let wanted = name.to_lowercase();
        let found = self.ignored.iter().any(|n| n.to_lowercase() == wanted);
        assert!(!found || !self.ignored.is_empty(), "found among some");
        assert!(self.ignored.len() <= IGNORED_MAX, "bounded");
        found
    }

    /// Ignores `name`, or stops ignoring it (`/ignore`, 007ce1d0's case 5); an empty name and
    /// a name past [`IGNORED_MAX`] do nothing.
    pub fn toggle_ignore(&mut self, name: &str) {
        let was = self.ignores(name);
        if was {
            let wanted = name.to_lowercase();
            self.ignored.retain(|n| n.to_lowercase() != wanted);
            self.changed = true;
        } else if !name.is_empty() && self.ignored.len() < IGNORED_MAX {
            self.ignored.insert(name.chars().take(NAME_CHARS_MAX).collect());
            self.changed = true;
        }
        assert!(self.ignored.len() <= IGNORED_MAX, "bounded");
        assert!(!was || !self.ignores(name), "no longer");
    }

    /// The file's text: a `name=value` line a value, then `name`, `direct` and `ignore` lines.
    pub fn to_text(&self) -> String {
        let mut text = String::new();
        for flag in FLAGS {
            text.push_str(&format!("{}={}\n", flag.key(), u8::from(self.flag(flag))));
        }
        text.push_str(&format!("MaxPing={}\n", self.ping_limit));
        text.push_str(&format!("BroadcastPort={}\n", self.broadcast_port));
        text.push_str(&format!("DefaultTab={}\n", self.default_tab));
        text.push_str(&format!("UserName={}\n", self.name));
        for (name, time) in &self.names {
            text.push_str(&format!("Name={time}\t{name}\n"));
        }
        for (address, name) in &self.direct {
            text.push_str(&format!("Direct={address}\t{name}\n"));
        }
        for name in &self.ignored {
            text.push_str(&format!("Ignore={name}\n"));
        }
        assert!(text.ends_with('\n'), "whole lines");
        text
    }

    /// Reads a file's text over the constructor's values: a line it does not know or cannot
    /// read is skipped, and what is absent stays at its default.
    pub fn from_text(text: &str, fresh: &str) -> Options {
        let mut options = Options::new(fresh);
        for line in text.lines().take(200 + DIRECT_MAX + IGNORED_MAX) {
            let Some((key, value)) = line.split_once('=') else { continue };
            if let Some(flag) = FLAGS.iter().copied().find(|f| f.key() == key) {
                options.flags[flag.at()] = value.trim() != "0";
                continue;
            }
            match key {
                "MaxPing" => {
                    if let Some(limit) =
                        value.trim().parse::<u16>().ok().filter(|l| PING_LIMITS.contains(l))
                    {
                        options.ping_limit = limit;
                    }
                }
                "BroadcastPort" => {
                    if let Some(port) = value.trim().parse::<u16>().ok().filter(|p| *p != 0) {
                        options.broadcast_port = port;
                    }
                }
                "DefaultTab" if !value.is_empty() => options.default_tab = value.to_owned(),
                "UserName" if !value.is_empty() => {
                    options.name = value.chars().take(NAME_CHARS_MAX).collect();
                }
                "Name" => {
                    let parsed =
                        value.split_once('\t').and_then(|(t, n)| Some((n, t.parse().ok()?)));
                    if let Some((name, time)) = parsed.filter(|(n, _)| !n.is_empty()) {
                        if options.names.len() < NAMES_MAX {
                            options.names.push((name.chars().take(NAME_CHARS_MAX).collect(), time));
                        }
                    }
                }
                "Direct" => {
                    let parsed =
                        value.split_once('\t').and_then(|(a, n)| Some((a.parse().ok()?, n)));
                    if let Some((address, name)) = parsed {
                        options.save_direct(address, name);
                    }
                }
                "Ignore" if !options.ignores(value) => options.toggle_ignore(value),
                _ => {}
            }
        }
        options.changed = false;
        assert!(options.names.len() <= NAMES_MAX, "bounded");
        assert!(PING_LIMITS.contains(&options.ping_limit), "a limit the combo offers");
        options
    }

    /// Loads the file under `here`, or the constructor's values when it is absent.
    pub fn load(here: &std::path::Path, fresh: &str) -> Options {
        let text = std::fs::read_to_string(here.join(PATH)).unwrap_or_default();
        Options::from_text(&text, fresh)
    }

    /// Saves it under `here` when something changed (`FUN_00749940` saves only a changed
    /// object); a failure to write is left for the next change to try again.
    pub fn save(&mut self, here: &std::path::Path) {
        if !self.changed {
            return;
        }
        let path = here.join(PATH);
        if std::fs::write(path, self.to_text()).is_ok() {
            self.changed = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A fresh object has every check on but "anonymous to friends", the port 8585 and the
    /// limit 25 (the constructor's stores at 00746f70 and 007479e0), and the combo's entry for
    /// 25 is the third, as `original-lan-options.png` shows "25".
    #[test]
    fn a_fresh_object_is_the_constructors() {
        let options = Options::new("Tyler");
        for flag in FLAGS {
            assert_eq!(options.flag(flag), flag != Flag::Anonymous, "{flag:?}");
        }
        assert_eq!((options.broadcast_port, options.ping_limit), (8585, 25));
        assert_eq!(options.ping_index(), 2);
        assert_eq!(options.default_tab, "LAN");
        assert!(!options.changed);
    }

    /// The combo's entries are 5, 15, 25, 35, 45 and 55, and a limit between two reads as the
    /// entry below it (`FUN_007aa200`).
    #[test]
    fn the_ping_combo_maps_both_ways() {
        let mut options = Options::new("a");
        for (index, limit) in PING_LIMITS.iter().enumerate() {
            options.set_ping_index(index);
            assert_eq!((options.ping_limit, options.ping_index()), (*limit, index));
        }
        options.ping_limit = 30;
        assert_eq!(options.ping_index(), 2);
        options.set_ping_index(99);
        assert_eq!(options.ping_limit, 55);
    }

    /// A setter marks the object changed only when the value differs (`FUN_007496d0` and its
    /// siblings), and Restore Defaults puts the values back and keeps the names.
    #[test]
    fn setters_mark_changes_and_restore_keeps_the_names() {
        let mut options = Options::new("a");
        options.set_flag(Flag::Banners, true);
        assert!(!options.changed, "the same value");
        options.set_flag(Flag::LobbySounds, false);
        options.set_ping_index(0);
        assert!(options.changed);
        options.use_name("Tyler", 100);
        options.restore_defaults();
        assert!(options.flag(Flag::LobbySounds));
        assert_eq!(options.ping_limit, 25);
        assert_eq!((options.name.as_str(), options.names.len()), ("Tyler", 1));
    }

    /// A name is entered with its time, over 50 drops the least recently used, and Remove takes
    /// the name in use out and falls back to the latest of the rest (007479e0, 00748980,
    /// 00749aa0, 00748a30, 00749d00).
    #[test]
    fn names_are_kept_most_recent_and_removal_falls_back() {
        let mut options = Options::new("x");
        options.use_name("", 1);
        assert!(options.names.is_empty(), "an empty name does nothing");
        for (at, name) in ["b", "a", "c"].iter().enumerate() {
            options.use_name(name, 10 + at as u64);
        }
        assert_eq!(options.names.iter().map(|n| n.0.as_str()).collect::<Vec<_>>(), ["a", "b", "c"]);
        options.use_name("a", 50);
        options.remove_name("Unknown1");
        assert_eq!(options.name, "c", "the latest of b (10) and c (12)");
        options.remove_name("Unknown1");
        options.remove_name("Unknown1");
        assert_eq!(options.name, "Unknown1", "none left: a fresh name");
        for at in 0..60 {
            options.use_name(&format!("n{at:02}"), 1000 + at);
        }
        assert_eq!(options.names.len(), NAMES_MAX);
        assert!(options.names.iter().all(|n| n.1 >= 1010), "the oldest were dropped");
    }

    /// The file round-trips, and a damaged line is skipped without touching the rest.
    #[test]
    fn the_file_round_trips() {
        let mut options = Options::new("x");
        options.set_flag(Flag::ChatSounds, false);
        options.set_ping_index(4);
        options.set_default_tab("Options");
        options.use_name("Tyler", 7);
        options.use_name("Ann", 9);
        let text = options.to_text();
        let mut back = Options::from_text(&text, "x");
        assert!(!back.changed);
        back.changed = true;
        assert_eq!(back, options);
        let damaged = format!("MaxPing=nonsense\nBroadcastPort=0\nName=zz\n{text}");
        let again = Options::from_text(&damaged, "x");
        assert_eq!(again.ping_limit, 45);
        assert_eq!(again.broadcast_port, 8585);
    }
    /// The saved games and the ignored names go through the file and Restore Defaults, and a
    /// second `/ignore` of a name in other letters forgets it.
    #[test]
    fn the_lists_are_kept() {
        let mut options = Options::new("Tyler");
        options.save_direct("10.0.0.2:33336".parse().unwrap(), "Theirs");
        options.toggle_ignore("Al Bo");
        options.restore_defaults();
        assert!(options.ignores("al bo"), "kept through Restore Defaults");
        assert_eq!(options.direct.len(), 1, "and the saved game");
        let again = Options::from_text(&options.to_text(), "Unknown1");
        assert_eq!((&again.ignored, &again.direct), (&options.ignored, &options.direct));
        options.toggle_ignore("AL BO");
        assert!(options.ignored.is_empty(), "heard again");
    }
}
