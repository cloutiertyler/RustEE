//! A LAN game in play over the original's protocol, as the session holds it: the peer that
//! steps the world by the host's ticks instead of by real time (`won::playing`), with the chat
//! audiences that decide which lines the person hears, and the notes the person is told.
//!
//! The peer is told the time; it reads no clock itself, so tests drive it with their own.

use game::command::Action;
use lockstep::Players;
use lockstep::wire::Removal;

/// What asked for a save of a game over the network: the save screen, whose form closes when it is
/// written, F4 (`crate::quick_save`), or the automatic save's timer, whose saves are trimmed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Asked {
    Screen,
    Quick,
    Automatic,
}

/// What the person is told of the game over the network.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Note {
    /// A chat line from world player `player` the person hears (`original_chat`): `prefix` is
    /// the speaker's channel's string, or the out string when the speaker is out (`out`).
    Said { player: u8, text: String, prefix: Option<u16>, out: bool },
    /// World player `player`'s chat audience: its chat type and custom recipients. Applied by
    /// the peer, never shown.
    Audience { player: u8, kind: u8, custom: u32 },
    /// World player `player` was removed for `reason`.
    Removed { player: u8, reason: Removal },
    /// On a client, the host (world player `player`, 0 when not known) was removed, out of sync
    /// or not (`EEClient::OnPlayerDropped` 004b02fc, slot 0xfe).
    HostRemoved { player: u8, out_of_sync: bool },
    /// This peer was removed for `reason`: its game is over (the original's message box,
    /// `crate::dropped`).
    Dropped(Removal),
    /// The game is over for this peer, and why.
    Ended(String),
    /// The game ended for this peer before it began: string `string` in a message box (0x271b
    /// the host is gone, 0x2717 removed by it), or 0 for a removal nothing is said of
    /// (`EEClient::HandleMessage` 004b0580, `HandleConnectionLost` 004b0b74).
    Dismissed { string: u32 },
    /// The host was lost before the game began, and the lobby the game came from says so, in
    /// these words of its own (`EEUserInterface::CancelGame` 0065fb7c).
    Dissolved(String),
    /// The host `lost` (0 when not known) was lost and world player `host` was elected to host
    /// the game on; this peer's own player when it is this peer (`original_migration` strings
    /// 0x7790, 0x7792 and 0x7793, `crate::host_lines`).
    Migrated { host: u8, lost: u8 },
    /// The host has sent nothing for a while: the milliseconds left before it counts as lost,
    /// or none once it is (string 0x779d).
    HostSilent { left_ms: Option<u32> },
    /// Who lags, as the host reports it (0xa8): the world players, a bit each from player 1,
    /// which the lag icons show, and whether it resent a tick (`crate::host_lines::LAGGING`).
    Lag { mask: u16, resent: bool },
    /// The host paused the game (true) or let it go on (false) (`crate::network_pause`).
    Paused(bool),
    /// World player `player` (the host) asked every peer to save the game under `name`
    /// (`lockstep::original_save`, 0x64): this peer writes its copy once the tick has run. With
    /// `closes_form` (the request's `+0x1d` clear, as the save screen's is), the server closes
    /// its form once its own copy is written (`SaveGameFromMessage_004b890f`). Every copy keeps
    /// `clock`, the host's (`+0x18`), in its header, so all are one file to a room.
    Save { player: u8, name: String, autosave: bool, closes_form: bool, clock: u32 },
}

impl Note {
    /// Whether the game is over for this peer with it.
    pub fn ends(&self) -> bool {
        matches!(
            self,
            Note::Ended(_) | Note::Dropped(_) | Note::Dismissed { .. } | Note::Dissolved(_)
        )
    }
}

/// A peer of a LAN game over the original's protocol.
#[derive(Debug)]
pub struct Peer {
    playing: Box<super::playing::Playing>,
    /// The person's world player.
    pub player: u8,
    /// Whether the game is over for this peer (it was removed, the host ended it, or the host
    /// was lost); the world then stands still.
    pub over: bool,
    /// Every player's chat audience, which decides the lines the person hears.
    channels: lockstep::original_chat::Channels,
    /// The person's new chat audience, its chat type and custom recipients, for the others at
    /// the next step.
    chosen: Option<(u8, u32)>,
}

impl Peer {
    /// The game's connection, for a test's network.
    #[cfg(test)]
    pub fn playing(&mut self) -> &mut super::playing::Playing {
        &mut self.playing
    }

    /// Every player's selection and saved groups as the peers hold them, for a save.
    pub fn everyones_groups(
        &self,
        world: &game::world::World<'_>,
    ) -> Vec<crate::control_groups::Held> {
        let held = crate::control_groups::everyone(self.playing.selections(), world);
        assert!(held.len() > usize::from(self.player), "the person's among them");
        held
    }

    /// A LAN game over the original's protocol, its world built (`crate::won::playing`).
    pub fn original(playing: super::playing::Playing) -> Peer {
        let own = playing.own();
        let recipients = playing.recipients();
        let mut peer = Peer {
            playing: Box::new(playing),
            player: own,
            over: false,
            channels: lockstep::original_chat::Channels::default(),
            chosen: None,
        };
        assert_eq!(peer.channels.kind(own), lockstep::original_chat::EVERYONE, "to everyone");
        for (player, custom) in (0u8..).zip(recipients) {
            peer.channels.load_custom(player, custom);
        }
        assert!(peer.player >= 1, "the person plays a slot");
        assert!(!peer.over, "a game starting");
        peer
    }

    /// The person's custom chat recipients as the game starts them, a bit each by player.
    pub fn own_recipients(&self) -> u32 {
        let custom = self.channels.custom_of(self.player);
        assert!(custom <= lockstep::original_chat::CUSTOM_ALL, "17 bits");
        assert!(self.chosen.is_none(), "before the person chose any");
        custom
    }

    /// The person chose whom their chat lines reach: chat type `kind` (the chat form's radio
    /// buttons, sending `EEMSelectPlayerChatType`) and the custom recipients `custom`, a bit
    /// each by world player (the diplomacy form's chat boxes, whose OK sends an
    /// `EEMSelectCustomPlayerForChat` for each box changed, `EEUIEDSOKButton::ProcessEvent`
    /// 005c5995). The others hear of both at the next step, in one message.
    pub fn choose_audience(&mut self, kind: u8, custom: u32) {
        assert!(u32::from(kind) <= lockstep::original_chat::CUSTOM, "one of the four types");
        let players = u32::try_from(game::world::PLAYER_COUNT_MAX).expect("a few players");
        let custom = custom & !(1 << self.player) & ((1 << players) - 1);
        self.channels.set(self.player, u32::from(kind), custom);
        self.chosen = Some((kind, custom));
        assert_eq!(self.channels.kind(self.player), u32::from(kind), "the person's own");
    }

    /// The notes the person is told, in order: audiences are applied, and of the chat lines
    /// only those the person hears are kept, with their prefixes (`EEMInGameChat::Execute`
    /// 004b78c7 on the receiving peer, `original_chat::Channels::hears`).
    fn listen(&mut self, world: &game::world::World<'_>, notes: Vec<Note>) -> Vec<Note> {
        let own = self.player;
        let listener = world.player(own);
        let mut kept = Vec::with_capacity(notes.len());
        for note in notes {
            match note {
                Note::Audience { player, kind, custom } => {
                    self.channels.set(player, u32::from(kind), custom);
                }
                Note::Said { player, text, .. } => {
                    let speaker = world.player(player);
                    let line = lockstep::original_chat::Line {
                        speaker: player,
                        listener: own,
                        speaker_in_game: speaker.is_some(),
                        hostile: speaker.is_some_and(|p| own < 32 && p.enemies & (1 << own) != 0),
                        speaker_out: speaker.is_some_and(|p| p.defeated),
                        listener_out: listener.is_some_and(|p| p.defeated),
                    };
                    if let Some(heard) = self.channels.hears(&line) {
                        kept.push(Note::Said {
                            player,
                            text,
                            prefix: heard.prefix,
                            out: heard.out,
                        });
                    }
                }
                other => kept.push(other),
            }
        }
        assert!(kept.iter().all(|n| !matches!(n, Note::Audience { .. })), "applied, not told");
        kept
    }

    /// One frame at `now_ms`: the person's `actions` and chat `lines` go out, and whatever
    /// arrived is played into `world`, with `players` (the computer players and triggers)
    /// thinking inside each tick. Returns what the person should be told.
    pub fn step(
        &mut self,
        now_ms: u64,
        (world, players): (&mut game::world::World<'_>, &mut dyn Players),
        (actions, lines): (&[Action], &[String]),
    ) -> Vec<Note> {
        if self.over {
            return Vec::new();
        }
        let tick = world.tick();
        let lines: Vec<&str> = lines.iter().map(String::as_str).filter(|l| !l.is_empty()).collect();
        let chosen = self.chosen.take();
        let notes = self.playing.step(now_ms, (world, players), (actions, &lines), chosen);
        let notes = self.listen(world, notes);
        self.over = notes.iter().any(Note::ends);
        assert!(world.tick() >= tick, "game time never runs backward");
        assert!(notes.len() < 1 << 16, "a frame's notes");
        notes
    }

    /// Whether this peer runs the server and the game goes on, so it alone can pause it
    /// (`crate::network_pause`).
    pub fn hosts_pause(&self) -> bool {
        let hosts = self.playing.hosts() && !self.over;
        assert!(!hosts || self.runs_server(), "only the server pauses");
        hosts
    }

    /// Whether this peer runs the game's server (the communications object's slot 4, which
    /// the options form asks before it shows Pause Game, `crate::briefing::options_hidden`):
    /// the host, never a joiner.
    pub fn runs_server(&self) -> bool {
        self.playing.hosts()
    }

    /// Whether Exit Game's Yes is refused with string 0x8027, "You cannot exit the game while
    /// the server is migrating." (`OnExitGame` 005d0b4f): the communications object's slot 11
    /// on the server (004c3727, its `+0x34b`), slot 10 on a client (004b056c, its `+0xf5`).
    /// Both are up from the election until the new host's restart runs, a few seconds later
    /// (`Feed::migrating`): `EEMGameRestarting::Execute` (004b6af8) clears them.
    pub fn exit_refused(&self) -> bool {
        let refused = self.playing.migrating() && !self.over;
        assert!(self.player >= 1, "the person plays a slot");
        refused
    }

    /// Whether more than one person plays (the communications object's `+0x2e`).
    pub fn multiplayer(&self) -> bool {
        self.playing.multiplayer()
    }

    /// Asks the host for the civilization `codes` and `name` (`EECBEditableCivilization::Apply`
    /// 006651d9's 0x7e); the host answers it itself.
    pub fn request_civilization(&mut self, codes: &[u16], name: &[u8]) {
        assert!(name.len() < 1 << 16, "a name");
        self.playing.request_civilization(codes, name);
    }

    /// Whether the game stands paused over the network for this peer.
    pub fn paused(&self) -> bool {
        self.playing.paused()
    }

    /// The host pauses (`pausing`) or unpauses the game for everyone; on any other peer,
    /// nothing.
    pub fn set_paused(&mut self, pausing: bool) {
        if !self.over {
            self.playing.set_paused(pausing);
        }
    }

    /// A joiner asks its host to pause or go on. Whether the request went out.
    pub fn request_pause(&mut self) -> bool {
        !self.over && self.playing.request_pause()
    }

    /// The host asks every peer to save the game as `name` (`EEUIESLESaveFile::ProcessEvent`
    /// 005d60cd's network branch, the quick save's 00649d51, or the automatic save's,
    /// `AutoSaveGame_00545b79`); any other peer does nothing, as the original's client does.
    /// Whether the request went out.
    pub fn request_save(&mut self, name: &str, asked: Asked) -> bool {
        !self.over && self.playing.request_save(name, asked)
    }

    /// Records the game from here on (`crate::tape`), before its first step.
    pub fn record(&mut self) {
        assert!(!self.over, "a game starting");
        self.playing.record();
        assert!(self.playing.log().is_some(), "recorded");
    }

    /// What the recording has not taken yet, when the game is recorded.
    pub fn log(&mut self) -> Option<&mut crate::tape::Log> {
        self.playing.log()
    }

    /// A LAN game's counts (tests): the ticks whose checksums everyone agreed on (the host's
    /// vote), and the ticks checksummed.
    #[cfg(test)]
    pub fn original_counts(&self) -> (u32, u32) {
        (self.playing.agreed, self.playing.checksummed)
    }
}

impl Drop for Peer {
    /// Leaving: a joiner says so, so it is removed at once rather than when its silence runs
    /// out.
    fn drop(&mut self) {
        self.playing.leave();
    }
}
