//! What the triggers put on the screen beyond the chat line, held between frames: the cinematic
//! mode (the interface hidden, the view narrowed to a letterbox, the person's input and camera
//! taken), fades, camera moves, minimap flares, a cinematic's subtitles, and the game's end.
//! `crate::triggers` sets it from the effects that run and the world's players; `crate::stage`
//! draws it; `main.rs` asks it whether the person's input and camera are held.
//!
//! The original (`notes/triggers.md` 4.2, 4.5): starting a cinematic
//! (`EEScenarioManager::StartCinematic` 005a1cda) saves the camera, unselects every player's
//! units, sets the main form's cinematic mode (`EEUIFMainGame::SetMode(0x11)`) and posts graphics
//! message 0x508 with 3000 ms, which narrows the view to a 2.35:1 band over three seconds
//! (`FUN_0050086f`, read each frame by `FUN_0050130d`); the interface's backgrounds are
//! hidden as the band starts to close (`FUN_0064fc73`). Ending it (`EndCinematic` 005a18d0)
//! posts 0x509, which opens the band again over three seconds (`FUN_00500823`), the interface
//! coming back once it is open (`FUN_0064ea61`), and restores the saved camera. Fades (player
//! kinds 7 and 8) post 0x506 and 0x507 with 3000 ms: 0x506 brings the scene's light
//! multiplier (`DAT_008a7f68`) up to 1 and 0x507 down to 0 (`FUN_00504442`, `FUN_0050448b`).
//! `EndCinematic` leaves the light alone; once the band is fully open, `UpdateTriggers` calls
//! `FUN_005a1c33`, which clears the cinematic flag, shows the interface and posts 0x506 with
//! 0 ms, so a scene left dark comes back lit at once.
//!
//! Scenario messages (media kind 2, `EESMEffect::Execute` 005ad29b) are queued (`FUN_0059fdf2`,
//! the manager's `+0x148` list, each entry flagged with whether it came from a cinematic) and
//! shown one at a time, in normal play as in a cinematic: `FUN_005a45ca` takes the first (in a
//! cinematic, the first flagged one) and posts 0x422, which puts it in the main game form's
//! scrolling label (`FUN_0064e711`, `UITLScrolling::ScrollText`) for the voice's length plus
//! 300 ms, or the effect's seconds without a voice; when the label is done it asks for the next.
//! The label wraps the text to its width and scrolls it upward when it has more lines than it
//! shows. Ending a cinematic drops the cinematic messages still queued (`EndCinematic`).

use std::time::Duration;

/// How long the view's transitions take: the letterbox closing and opening and the fades, each
/// posted with 3000 ms.
pub const RAMP_MS: u64 = 3000;
/// How long the minimap flashes after an announced attack, and after a flare
/// (`EEPPlayerEventList::FlashMiniMapAt_0055f255` sets the list's `+0x18` to the floats at
/// `0x827c60` and, for kind 3, `0x82c40c`, read from the binary: 10000.0 and 20000.0), counted
/// down in game time by the player's upkeep (`UpdateAlerts_0055f4f7`, the flash off at 0).
pub const FLASH_ATTACK_MS: u64 = 10_000;
pub const FLASH_FLARE_MS: u64 = 20_000;
/// How long a camera move takes when its effect gives no time: a cut.
const CUT_MS: u64 = 0;
/// Queued messages kept at once.
const MESSAGES_MAX: usize = 32;
/// How long a message shows when the effect gives no seconds: by its length, at least four
/// seconds **[guess: for a message whose voice the port cannot find; the original gives the
/// label the effect's seconds, 0 in most campaign messages]**.
pub const MESSAGE_MS_PER_CHARACTER: u64 = 65;
pub const MESSAGE_MS_MIN: u64 = 4000;
/// What a message's label adds to its voice's length (`FUN_0064e711`: the play time + 300).
pub const VOICE_EXTRA_MS: u64 = 300;
const _: () = assert!(RAMP_MS > 0 && CUT_MS == 0);
const _: () = assert!(FLASH_FLARE_MS == 2 * FLASH_ATTACK_MS && MESSAGES_MAX > 0);
const _: () = assert!(MESSAGE_MS_PER_CHARACTER > 0 && MESSAGE_MS_MIN >= 1000);

/// How long a message shows: the effect's seconds, or with none, by its length
/// ([`MESSAGE_MS_PER_CHARACTER`], at least [`MESSAGE_MS_MIN`]); at most ten minutes.
pub fn message_ms(line: &str, seconds: u32) -> u64 {
    let characters = u64::try_from(line.chars().count()).unwrap_or(u64::MAX);
    let length_ms = if seconds == 0 {
        characters.saturating_mul(MESSAGE_MS_PER_CHARACTER).max(MESSAGE_MS_MIN)
    } else {
        u64::from(seconds) * 1000
    };
    let length_ms = length_ms.min(600_000);
    assert!(length_ms >= 1000, "shown for a while");
    assert!(seconds != 0 || length_ms >= MESSAGE_MS_MIN, "by its length, at least the least");
    assert!(length_ms <= 600_000, "at most ten minutes");
    length_ms
}

/// A value moving linearly from `from` to `to` over [`RAMP_MS`] from `start_ms`, as the
/// original's transitions move: whatever the start, they arrive in the same time.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ramp {
    from: f32,
    to: f32,
    start_ms: u64,
}

impl Ramp {
    /// A value standing still.
    pub fn steady(value: f32) -> Ramp {
        assert!((0.0..=1.0).contains(&value), "a fraction");
        let ramp = Ramp { from: value, to: value, start_ms: 0 };
        assert_eq!(ramp.at(0), value, "it stands");
        assert_eq!(ramp.target(), value, "and goes nowhere");
        ramp
    }

    /// The value at `now_ms`.
    pub fn at(&self, now_ms: u64) -> f32 {
        let passed = now_ms.saturating_sub(self.start_ms).min(RAMP_MS);
        #[allow(clippy::cast_precision_loss, reason = "at most three seconds of milliseconds")]
        let t = passed as f32 / RAMP_MS as f32;
        let value = if passed >= RAMP_MS { self.to } else { self.from + (self.to - self.from) * t };
        assert!((0.0..=1.0).contains(&value), "a fraction");
        assert!(passed < RAMP_MS || value == self.to, "it arrives");
        assert!(value >= self.from.min(self.to) && value <= self.from.max(self.to), "between");
        value
    }

    /// Starts moving toward `to` at `now_ms`, from where it is.
    fn toward(&mut self, to: f32, now_ms: u64) {
        assert!((0.0..=1.0).contains(&to), "a fraction");
        let from = self.at(now_ms);
        *self = Ramp { from, to, start_ms: now_ms };
        assert_eq!(self.at(now_ms), from, "no jump");
        assert_eq!(self.at(now_ms + RAMP_MS), to, "arriving in time");
        assert_eq!(self.start_ms, now_ms, "starting now");
    }

    /// Where it is going.
    pub fn target(&self) -> f32 {
        assert!((0.0..=1.0).contains(&self.to), "a fraction");
        assert!((0.0..=1.0).contains(&self.from), "from a fraction");
        assert!(self.from.is_finite() && self.to.is_finite(), "on numbers");
        self.to
    }
}

/// A camera move under way: from where the camera stood to a map point over `length_ms`.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Glide {
    from: (f32, f32),
    to: (f32, f32),
    start_ms: u64,
    length_ms: u64,
}

impl Glide {
    /// Where the camera looks at `now_ms`, and whether it has arrived.
    fn at(&self, now_ms: u64) -> ((f32, f32), bool) {
        let passed = now_ms.saturating_sub(self.start_ms);
        assert!(self.to.0.is_finite() && self.to.1.is_finite(), "to a point on numbers");
        if passed >= self.length_ms {
            return (self.to, true);
        }
        assert!(self.length_ms > 0, "a cut arrives at once");
        #[allow(clippy::cast_precision_loss, reason = "seconds of milliseconds")]
        let t = passed as f32 / self.length_ms as f32;
        let at = (
            self.from.0 + (self.to.0 - self.from.0) * t,
            self.from.1 + (self.to.1 - self.from.1) * t,
        );
        assert!((0.0..1.0).contains(&t), "under way");
        assert!(at.0.is_finite() && at.1.is_finite(), "on numbers");
        (at, false)
    }
}

/// A queued message: its text, how long it shows, whether it came in a cinematic, its voice and
/// its speaker's class.
type Queued = (String, u64, bool, Option<String>, Option<u16>);

/// What the triggers show beyond the chat line, and whether they hold the person's input.
#[derive(Debug)]
pub struct Presentation {
    /// The game time of the frame, in milliseconds (the session's played time).
    now_ms: u64,
    /// The mip levels the models' and the effects' textures lose (`MIP Levels to Drop`).
    pub levels_dropped: u32,
    cinematic: bool,
    /// The view's band: 1 the whole view, 0 the cinematic letterbox (`DAT_008a7f74`).
    pub letterbox: Ramp,
    /// The scene's light: 1 lit, 0 black (`DAT_008a7f68`).
    pub brightness: Ramp,
    /// A camera move asked for and not yet begun (the camera is not at hand when the effect
    /// runs): the map point and the seconds it takes.
    asked: Option<((f32, f32), u32)>,
    glide: Option<Glide>,
    /// A camera effect asked for, for the cinematic camera (`crate::shots`).
    shot: Option<crate::shots::Request>,
    /// The cinematic camera, from a cinematic's first camera effect to its end; outside one,
    /// from an effect with a zoom to the person's next scroll or zoom.
    director: Option<crate::shots::Director>,
    /// The camera as an effect outside a cinematic last left it: the person steering it from
    /// there takes it back.
    given: Option<view::scene::Camera>,
    /// Where on each class's model the camera looks, for the cinematic camera and the follow.
    pub focus_points: crate::focus_points::FocusPoints,
    /// When the camera was last directed, for the cinematic camera's glide.
    directed_ms: u64,
    /// The camera when the cinematic began, to stand there again at its end.
    saved: Option<view::scene::Camera>,
    /// A cinematic edge the camera has not been told of: true begun, false ended.
    edge: Option<bool>,
    /// The camera as the triggers last left it while they hold it: the person's steering since
    /// is undone.
    pinned: Option<view::scene::Camera>,
    /// The minimap's flash (the main screen's `+0x1216c..+0x12185`): one map point at a time,
    /// until a game time, and whether this frame tints it red (`EEUIMiniMap` `+0xe1`).
    flash: Option<((f32, f32), u64)>,
    flash_red: bool,
    /// The person's events, which Space visits in turn (`crate::camera_keys`): each flare
    /// raises one, as `MinimapFlare_0055eda6` adds its event to the player's list.
    pub events: crate::camera_keys::Events,
    /// Scenario messages waiting their turn: the text, how long it shows, whether it came in a
    /// cinematic, its voice, and its speaker's class (the portrait beside the box).
    queued: std::collections::VecDeque<Queued>,
    /// Sounds to start: a message's voice as it shows, or a played sound.
    sounds: Vec<String>,
    /// The messages that began to show, for the chat log form's history.
    begun: Vec<String>,
    /// The message showing: its text, when it began, how long it shows, and whether it came in
    /// a cinematic, and its speaker's class.
    showing: Option<(String, u64, u64, bool, Option<u16>)>,
    /// A cinematic has ended, and the scene is lit again once the band is open.
    relight: bool,
    /// A cinematic's band has opened: the pointer goes to the middle of the frame
    /// (`FinishCinematic_005a1c33` writes half the screen into `RTSMouse`), once.
    recentre: bool,
    /// A cinematic began or finished, and the one-shot sounds are due to be stopped.
    one_shots_due: bool,
    /// The game's end for the person: whether they won.
    pub over: Option<bool>,
    /// What the in-game form's win/lose label ("SRMWin/Lose*", 246, the one "GAME PAUSED"
    /// uses) says once the game is over: "You are Victorious!" or "You have been Defeated!"
    /// (`Language.dll` 0x76c1, 0x76c2, set by `EEUIFMainGame::SetPauseText` 0064eb02 from the
    /// local player's result `+0xa30`).
    pub headline: String,
    /// The names effects gave a player's classes, by owner and class: the status panel shows
    /// one in place of the class's own (`EESMEffect::SetObjectName_005ac64e`). Those of the
    /// file the game started from are there until an effect gives another.
    pub class_names: crate::help_text::GivenNames,
    /// The file's own names (`crate::given_names`), and how many effects' names lie over them.
    file_names: crate::help_text::GivenNames,
    named: usize,
}

impl Presentation {
    /// The classes named in the game's file take their `names`; no effect has named any yet.
    pub fn name_by_file(&mut self, names: crate::help_text::GivenNames) {
        self.class_names.clone_from(&names);
        (self.file_names, self.named) = (names, 0);
        assert_eq!(self.class_names, self.file_names, "the file's alone");
        assert!(self.class_names.values().all(|n| !n.is_empty()), "names with letters");
    }

    /// Lays the names `given` by `effects` effects over the file's.
    pub fn name_by_effects(&mut self, effects: usize, given: crate::help_text::GivenNames) {
        assert!(given.len() <= effects, "a name a class at most");
        self.class_names.clone_from(&self.file_names);
        self.class_names.extend(given);
        self.named = effects;
        assert!(self.class_names.len() >= self.file_names.len(), "the file's stay");
    }

    /// How many effects' names lie over the file's ([`Presentation::name_by_effects`]).
    pub fn effects_named(&self) -> usize {
        assert!(self.named > 0 || self.class_names == self.file_names, "the file's alone");
        self.named
    }

    /// The names the file gave, for the same file's game started again.
    pub fn file_names(&self) -> &crate::help_text::GivenNames {
        assert!(self.file_names.values().all(|n| !n.is_empty()), "names with letters");
        &self.file_names
    }

    pub fn new() -> Presentation {
        let made = Presentation {
            now_ms: 0,
            levels_dropped: 0,
            cinematic: false,
            letterbox: Ramp::steady(1.0),
            brightness: Ramp::steady(1.0),
            asked: None,
            glide: None,
            shot: None,
            director: None,
            given: None,
            focus_points: crate::focus_points::FocusPoints::default(),
            directed_ms: 0,
            saved: None,
            edge: None,
            pinned: None,
            flash: None,
            flash_red: true,
            events: crate::camera_keys::Events::default(),
            queued: std::collections::VecDeque::new(),
            sounds: Vec::new(),
            begun: Vec::new(),
            showing: None,
            relight: false,
            recentre: false,
            one_shots_due: false,
            over: None,
            headline: String::new(),
            class_names: crate::help_text::GivenNames::new(),
            file_names: crate::help_text::GivenNames::new(),
            named: 0,
        };
        assert!(made.interface_shown(), "a game starts with its interface");
        assert!(!made.holds_input() && !made.holds_camera(), "and the person's hands free");
        assert!(made.over.is_none() && made.headline.is_empty(), "a game not yet over");
        made
    }

    /// Moves the presentation's clock to the game time `played`, a frame on: the minimap's flash
    /// goes once its time is up, and while it lasts draws in its other tint (`DrawPolygons`
    /// 0065df8a switches `+0xe1` after each frame it draws, and sets it while nothing flashes,
    /// so a flash starts red); the next message shows when the last is done, and once a
    /// cinematic's band has opened the scene is lit again.
    pub fn set_time(&mut self, played: Duration) {
        let now = u64::try_from(played.as_millis()).unwrap_or(u64::MAX);
        assert!(now >= self.now_ms || now == 0, "game time runs forward (or starts again)");
        self.now_ms = now;
        self.flash = self.flash.filter(|(_, until)| now < *until);
        self.flash_red = self.flash.is_none() || !self.flash_red;
        if self.relight && !self.cinematic && self.letterbox.at(now) >= 1.0 {
            self.brightness = Ramp::steady(1.0);
            self.relight = false;
            self.recentre = true;
        }
        self.next_message();
        assert!(self.flash.is_none_or(|(_, until)| until > now), "a flash with time left");
        assert!(self.queued.len() <= MESSAGES_MAX, "a bounded queue");
        assert_eq!(self.now_ms(), now, "the clock moved");
    }

    /// The presentation's clock, in milliseconds of game time.
    pub fn now_ms(&self) -> u64 {
        assert!(self.flash.is_none_or(|(at, _)| at.0.is_finite() && at.1.is_finite()), "a point");
        assert!(self.showing.as_ref().is_none_or(|m| m.1 <= self.now_ms), "a message begun");
        assert!(self.glide.is_none_or(|g| g.start_ms <= self.now_ms), "a glide begun by now");
        self.now_ms
    }

    pub fn cinematic(&self) -> bool {
        assert!(!self.cinematic || self.letterbox.target() == 0.0, "a cinematic closes the band");
        assert!(self.cinematic || self.letterbox.target() == 1.0, "and only a cinematic");
        assert!(self.cinematic || self.queued.iter().all(|m| !m.2), "its messages belong to one");
        self.cinematic
    }

    /// A cinematic begins or ends: the band closes or opens over three seconds, and the camera
    /// is saved or restored at the next [`Presentation::direct`]. Ending one drops its queued
    /// messages, leaves the light as it is, and lights the scene at once when the band is open
    /// again (`FUN_005a1c33`'s 0x506 with 0 ms).
    pub fn set_cinematic(&mut self, on: bool) {
        if on == self.cinematic {
            return;
        }
        self.cinematic = on;
        self.letterbox.toward(if on { 0.0 } else { 1.0 }, self.now_ms);
        self.edge = Some(on);
        self.relight = !on;
        // Starting one hides the label and drops the messages from normal play; ending one drops
        // the cinematic's own (`StartCinematic`, `EndCinematic`).
        self.queued.retain(|m| m.2 == on);
        if self.showing.as_ref().is_some_and(|m| m.3 != on) {
            self.showing = None;
        }
        self.next_message();
        assert_eq!(self.edge, Some(on), "the camera is told");
        assert!(self.queued.iter().all(|m| m.2 == on), "the other kind of messages dropped");
        assert_eq!(self.letterbox.target() == 0.0, on, "the band follows");
    }

    /// Whether the interface shows: not in a cinematic, nor while its band opens again. The
    /// game's end keeps it: the original says the result in the form's win/lose label and
    /// leaves the form as it was (`EEPhysics::EndGame_00545d2a`, `SetPauseText` 0064eb02).
    pub fn interface_shown(&self) -> bool {
        let shown = !self.cinematic && self.letterbox.at(self.now_ms) >= 1.0;
        assert!(!shown || !self.cinematic, "a cinematic hides it");
        assert!(!shown || self.letterbox.at(self.now_ms) >= 1.0, "with the band open");
        shown
    }

    /// Whether the person's input is held from the world and the interface: while the
    /// interface is hidden.
    pub fn holds_input(&self) -> bool {
        let held = !self.interface_shown();
        assert!(!self.cinematic || held, "a cinematic takes the input");
        assert!(held || self.letterbox.at(self.now_ms) >= 1.0, "free only with the band open");
        held
    }

    /// Whether the camera is the triggers' rather than the person's: in a cinematic.
    pub fn holds_camera(&self) -> bool {
        let held = self.cinematic;
        assert!(!held || self.holds_input(), "a held camera holds the input too");
        assert!(held || !self.cinematic, "and so does a cinematic");
        held
    }

    /// A camera move to map point `to` over `seconds` (0 a cut), begun at the next
    /// [`Presentation::direct`].
    pub fn move_camera(&mut self, to: (f32, f32), seconds: u32) {
        assert!(to.0.is_finite() && to.1.is_finite(), "a point on numbers");
        assert!(to.0.abs() < 1.0e6 && to.1.abs() < 1.0e6, "a point near a map");
        self.asked = Some((to, seconds.min(600)));
        assert!(self.asked.is_some_and(|(_, s)| s <= 600), "at most ten minutes");
    }

    /// A camera effect for the cinematic camera (`crate::shots`), taken at the next
    /// [`Presentation::direct`]; outside a cinematic one without a zoom is left to its
    /// [`Presentation::move_camera`], which glides the person's camera instead.
    pub fn shoot(&mut self, request: crate::shots::Request) {
        assert!(request.seconds < 1 << 24, "seconds of a key");
        assert!(request.path.len() < 1 << 16, "a bounded path");
        self.shot = Some(request);
        assert!(self.shot.is_some(), "kept for the camera");
        assert!(self.shot.as_ref().is_some_and(|r| r.seconds <= 600), "at most ten minutes");
    }

    /// A fade: toward lit (player kind 7, message 0x506) or black (kind 8, 0x507).
    pub fn fade(&mut self, lit: bool) {
        let to = if lit { 1.0 } else { 0.0 };
        self.brightness.toward(to, self.now_ms);
        assert_eq!(self.brightness.target(), to, "going there");
        assert_eq!(self.brightness.at(self.now_ms + RAMP_MS), to, "within three seconds");
        assert!(self.brightness.at(self.now_ms) <= 1.0, "from a fraction");
    }

    /// A flare's event at map point `at`, which Space visits; the minimap's flash comes with its
    /// announcement ([`Presentation::flash_at`]).
    pub fn flare(&mut self, at: (f32, f32)) {
        assert!(at.0.is_finite() && at.1.is_finite(), "a point on numbers");
        #[allow(clippy::cast_possible_truncation, reason = "map points")]
        let tile = (at.0.floor() as i32, at.1.floor() as i32);
        self.events.raise(tile);
    }

    /// An announced attack or flare for the person (`EEPPlayerEventList::FlashMiniMapAt_0055f255`
    /// from `Announce` 0055f14c, whether or not its sound plays): the minimap flashes at `at`, the
    /// event's tile as floats, in place of any flash before, for `length_ms` of game time.
    pub fn flash_at(&mut self, at: (f32, f32), length_ms: u64) {
        assert!(at.0.is_finite() && at.1.is_finite(), "a point on numbers");
        assert!(length_ms == FLASH_ATTACK_MS || length_ms == FLASH_FLARE_MS, "an event's time");
        self.flash = Some((at, self.now_ms + length_ms));
        assert!(self.flash.is_some_and(|(_, until)| until > self.now_ms), "flashing from now");
    }

    /// A scenario message (media kind 2) queued for the message label: shown for its voice's
    /// length plus 300 ms when it has one (`FUN_0064e711`), else for `seconds` (the effect's
    /// `+0x140`), or by its length when that is 0 ([`message_ms`]). The voice starts as it shows.
    #[cfg(test)]
    pub fn queue_message(&mut self, line: &str, seconds: u32, voice: Option<(&str, u64)>) {
        self.queue_spoken(line, seconds, voice, None);
    }

    /// [`Presentation::queue_message`] with the speaker's class, whose portrait shows beside
    /// the message (`FUN_0064e711`: the effect's object's first unit's class, `+0x30`).
    pub fn queue_spoken(
        &mut self,
        line: &str,
        seconds: u32,
        voice: Option<(&str, u64)>,
        speaker: Option<u16>,
    ) {
        assert!(!line.trim().is_empty(), "a line with something to say");
        if self.queued.len() == MESSAGES_MAX {
            self.queued.pop_front();
        }
        let length_ms = voice.map_or_else(|| message_ms(line, seconds), |v| v.1 + VOICE_EXTRA_MS);
        let spoken = voice.map(|v| v.0.to_string());
        assert!(spoken.as_ref().is_none_or(|v| !v.is_empty()), "a voice has a name");
        assert!(length_ms >= VOICE_EXTRA_MS, "shown at least the voice's margin");
        let entry = (line.to_string(), length_ms.min(600_000), self.cinematic, spoken, speaker);
        self.queued.push_back(entry);
        self.next_message();
        assert!(self.queued.len() <= MESSAGES_MAX, "a bounded queue");
        assert!(self.showing.is_some(), "something shows");
        assert!(self.queued.iter().all(|m| m.1 >= VOICE_EXTRA_MS), "each shown for a while");
    }

    /// A cinematic began or finished (`StartCinematic` 005a1cda, `FinishCinematic` 005a1c33,
    /// each ending with `SESoundManager::StopAllOneShotSounds`): the one-shot sounds are to stop.
    pub fn stop_one_shots(&mut self) {
        self.one_shots_due = true;
        assert!(self.one_shots_due, "asked");
    }

    /// Whether the pointer is to go to the middle of the frame, once: a cinematic's band has just
    /// opened (`FinishCinematic_005a1c33`).
    pub fn take_recentre(&mut self) -> bool {
        let due = std::mem::take(&mut self.recentre);
        assert!(!self.recentre, "taken");
        assert!(!due || !self.relight, "with the scene lit");
        due
    }

    /// Whether the one-shot sounds are due to stop, once.
    pub fn take_one_shots_stop(&mut self) -> bool {
        let due = std::mem::take(&mut self.one_shots_due);
        assert!(!self.one_shots_due, "taken");
        due
    }

    /// A sound played at once (media kind 0), started by the caller with the next voices.
    pub fn play(&mut self, name: &str) {
        assert!(!name.is_empty(), "a sound has a name");
        if self.sounds.len() < MESSAGES_MAX {
            self.sounds.push(name.to_string());
        }
        assert!(self.sounds.len() <= MESSAGES_MAX, "a bounded list");
    }

    /// The sounds to start now: the voices of the messages that began showing and the sounds
    /// played since the last call.
    pub fn take_sounds(&mut self) -> Vec<String> {
        let taken = std::mem::take(&mut self.sounds);
        assert!(self.sounds.is_empty(), "taken");
        assert!(taken.len() <= MESSAGES_MAX, "a bounded list");
        taken
    }

    /// The messages that began to show since the last call, oldest first.
    pub fn take_begun(&mut self) -> Vec<String> {
        let taken = std::mem::take(&mut self.begun);
        assert!(self.begun.is_empty(), "taken");
        assert!(taken.len() <= MESSAGES_MAX, "a bounded list");
        taken
    }

    /// Shows the next queued message when none is showing or the last has had its time; in a
    /// cinematic, only one that came in a cinematic (`FUN_005a45ca`).
    fn next_message(&mut self) {
        let now = self.now_ms;
        if self.showing.as_ref().is_some_and(|m| now.saturating_sub(m.1) >= m.2) {
            self.showing = None;
        }
        if self.showing.is_none() {
            let cinematic = self.cinematic;
            let next = self.queued.iter().position(|m| m.2 || !cinematic);
            if let Some((line, length_ms, from, voice, speaker)) =
                next.and_then(|i| self.queued.remove(i))
            {
                if self.begun.len() < MESSAGES_MAX {
                    self.begun.push(line.clone());
                }
                self.showing = Some((line, now, length_ms, from, speaker));
                if let Some(voice) = voice.filter(|_| self.sounds.len() < MESSAGES_MAX) {
                    self.sounds.push(voice);
                }
                assert!(self.sounds.len() <= MESSAGES_MAX, "a bounded list");
            }
        }
        assert!(self.showing.as_ref().is_none_or(|m| m.2 > 0), "a message shows for a while");
        assert!(self.showing.as_ref().is_none_or(|m| m.1 <= now), "begun by now");
        let waiting = self.queued.iter().any(|m| m.2 || !self.cinematic);
        assert!(self.showing.is_some() || !waiting, "nothing waits while the label is free");
    }

    /// The message showing gives way to the next at once, or to none, and the one-shot sounds
    /// stop (`ShowNextDialogMessage_005a45ca`, which Escape posts as thread message 0x508: it
    /// stops them before a voiced message, and with none left as it hides the label, 0x432).
    pub fn skip_message(&mut self) {
        let next = self.queued.iter().find(|m| m.2 || !self.cinematic);
        if next.is_none_or(|m| m.3.is_some()) {
            self.stop_one_shots();
        }
        self.showing = None;
        self.next_message();
        assert!(self.showing.is_some() || self.queued.iter().all(|m| !m.2 && self.cinematic));
        assert!(self.queued.len() <= MESSAGES_MAX, "a bounded queue");
    }

    /// The game has ended for the person: won or lost. The first word stands.
    pub fn end(&mut self, won: bool) {
        if self.over.is_none() {
            self.over = Some(won);
            self.asked = None;
            self.shot = None;
            self.headline = headline(won);
        }
        assert!(self.over.is_some(), "ended");
        assert!(!self.headline.is_empty(), "words for the label");
        assert!(self.asked.is_none(), "and the camera stays");
    }

    /// The minimap's flash while it lasts: its map point, and whether this frame tints it red
    /// (`EEUIMiniMap::DrawPolygons` 0065df8a alternates the tints each frame, red first).
    pub fn flash(&self) -> Option<((f32, f32), bool)> {
        let flash = self.flash.filter(|(_, until)| self.now_ms < *until);
        assert!(flash.is_none_or(|(at, _)| at.0.is_finite() && at.1.is_finite()), "a point");
        flash.map(|(at, _)| (at, self.flash_red))
    }

    /// The message showing, the milliseconds it has shown and the milliseconds it shows.
    pub fn message_time(&self) -> Option<(&str, (u64, u64))> {
        let (line, start, length_ms, ..) = self.showing.as_ref()?;
        let elapsed = self.now_ms.saturating_sub(*start).min(*length_ms);
        assert!(*length_ms > 0, "a message shows for a while");
        assert!(elapsed <= *length_ms, "within its time");
        Some((line.as_str(), (elapsed, *length_ms)))
    }

    /// The class of the message's speaker, when the effect names one.
    pub fn speaker(&self) -> Option<u16> {
        let speaker = self.showing.as_ref().and_then(|m| m.4);
        assert!(speaker.is_none() || self.showing.is_some(), "a message's speaker");
        speaker
    }

    /// The message showing, and how far through its time it is (0 to 1).
    pub fn message(&self) -> Option<(&str, f32)> {
        let (line, start, length_ms, ..) = self.showing.as_ref()?;
        #[allow(clippy::cast_precision_loss, reason = "minutes of milliseconds")]
        let through = (self.now_ms.saturating_sub(*start) as f32 / *length_ms as f32).min(1.0);
        assert!(*length_ms > 0, "a message shows for a while");
        assert!(!line.trim().is_empty(), "a message with something to say");
        assert!((0.0..=1.0).contains(&through), "a fraction");
        Some((line.as_str(), through))
    }

    /// Moves `camera` as the triggers ask, undoing the person's steering while they hold it:
    /// saved as a cinematic begins and put back as it ends (`StartCinematic` and
    /// `EndCinematic` keep the camera's keys). In a cinematic, camera effects drive the
    /// cinematic camera (`crate::shots`: zoom mode 3, its keys and what it follows) from the
    /// first one on, reading `world`. Outside one, an effect with a zoom does the same without
    /// taking the person's hands (`FUN_005b007c` has no test of the cinematic): the camera
    /// stands in mode 3 until the person scrolls or zooms ([`Presentation::released`]); one
    /// without a zoom glides the person's camera to its place over its seconds **[port: its
    /// look-at and its follow are not taken]**.
    pub fn direct(
        &mut self,
        camera: &mut view::scene::Camera,
        world: Option<&game::world::World<'_>>,
    ) {
        if let Some(pinned) = self.pinned.take() {
            *camera = pinned;
        }
        self.cinematic_edge(camera);
        let since_ms = self.now_ms.saturating_sub(self.directed_ms);
        self.directed_ms = self.now_ms;
        self.released(camera, world);
        let shot = self.shot.take().filter(|s| self.cinematic || s.zoom.is_some());
        if let (Some(request), Some(world)) = (shot, world) {
            self.asked = None;
            self.glide = None;
            self.director
                .get_or_insert_with(|| {
                    crate::shots::Director::new(camera, self.focus_points.clone())
                })
                .take(&request, world);
        }
        if let (Some(director), Some(world)) = (&mut self.director, world) {
            #[allow(clippy::cast_precision_loss, reason = "a frame's milliseconds")]
            let seconds = since_ms.min(1000) as f32 / 1000.0;
            *camera = director.frame(world, seconds);
            self.given = (!self.cinematic).then_some(*camera);
        }
        self.glide_camera(camera);
        if self.holds_camera() {
            self.pinned = Some(*camera);
        }
        assert_eq!(self.pinned.is_some(), self.holds_camera(), "pinned while held");
        assert!(self.asked.is_none() && self.edge.is_none(), "every request taken");
        assert!(camera.target.0.is_finite() && camera.target.1.is_finite(), "on numbers");
        assert!(self.shot.is_none(), "a shot is taken or dropped each frame");
        assert_eq!(self.directed_ms, self.now_ms, "directed now");
    }

    /// A cinematic's start saves the camera; its end puts the camera back as it was and stops
    /// the cinematic camera.
    fn cinematic_edge(&mut self, camera: &mut view::scene::Camera) {
        match self.edge.take() {
            Some(true) => {
                self.saved = Some(*camera);
                (self.director, self.given) = (None, None);
            }
            Some(false) => {
                self.director = None;
                self.shot = None;
                if let Some(back) = self.saved.take() {
                    self.glide = None;
                    self.asked = None;
                    *camera = back;
                }
            }
            None => {}
        }
        assert!(self.edge.is_none(), "the edge taken");
        assert!(!self.cinematic || self.given.is_none(), "a cinematic holds its camera");
    }

    /// Whether a camera effect outside a cinematic holds the view (zoom mode 3).
    pub fn directed(&self) -> bool {
        let directed = self.given.is_some();
        assert!(!directed || self.director.is_some(), "by its director");
        assert!(!directed || !self.cinematic, "and not in a cinematic");
        directed
    }

    /// The person steered a camera that an effect outside a cinematic left in mode 3: the
    /// camera is put back in the play mode at zoom 1.0, at once, over the point it looks at
    /// (the wheel's 005d9417; `Scroll` 0051e2e6, which then scrolls). A camera path takes the
    /// person's hands while it plays (`+0xfe`), so steering it does nothing.
    fn released(
        &mut self,
        camera: &mut view::scene::Camera,
        world: Option<&game::world::World<'_>>,
    ) {
        let Some(given) = self.given else { return };
        let steered = (camera.target.0, camera.target.1) != (given.target.0, given.target.1)
            || crate::scene::zoom_of(camera) != crate::scene::zoom_of(&given);
        let playing = self.director.as_ref().is_some_and(crate::shots::Director::playing);
        if !steered || playing {
            return;
        }
        let at = (camera.target.0, camera.target.1);
        let ground = world.and_then(|w| w.map().height_at(at.0, at.1)).unwrap_or(0.0);
        *camera = view::scene::Camera::perspective(at, ground, 1.0);
        crate::kept_options::set_zoom_mode(camera.zoom_mode); // mode 3 leaves the normal one
        (self.director, self.given) = (None, None);
        assert!(!self.directed(), "the person's again");
        assert!(crate::scene::zoom_of(camera) == 1.0, "at the farthest");
    }

    /// A camera move outside the cinematic camera: the person's camera glides to its place.
    fn glide_camera(&mut self, camera: &mut view::scene::Camera) {
        if let Some((to, seconds)) = self.asked.take() {
            let length_ms = if seconds == 0 { CUT_MS } else { u64::from(seconds) * 1000 };
            let from = (camera.target.0, camera.target.1);
            self.glide = Some(Glide { from, to, start_ms: self.now_ms, length_ms });
        }
        if let Some(glide) = self.glide {
            let ((x, y), arrived) = glide.at(self.now_ms);
            camera.target = (x, y, camera.target.2);
            if arrived {
                self.glide = None;
            }
        }
        assert!(self.asked.is_none(), "taken");
        assert!(self.glide.is_none_or(|g| g.start_ms <= self.now_ms), "begun by now");
        assert!(camera.target.0.is_finite() && camera.target.1.is_finite(), "on numbers");
    }
}

/// The game-over screen's words from the user's language DLL, or a plain word without it.
fn headline(won: bool) -> String {
    let id = if won { 0x76c1 } else { 0x76c2 };
    let dll = crate::hud::language(std::path::Path::new("."));
    let mut text = [0u16; 128];
    let found = dll.as_deref().and_then(|d| db::strings::string(d, id, &mut text).ok());
    let words = found.map_or_else(
        || if won { "Victory" } else { "Defeat" }.to_string(),
        |n| String::from_utf16_lossy(&text[..n]),
    );
    assert!(!words.is_empty(), "something to say");
    assert!(words.len() < 512, "a short line");
    assert!(found.is_some() || words == "Victory" || words == "Defeat", "a plain word else");
    words
}

/// Skips the cinematic playing when the person presses Escape: the cinematic's keyboard mode
/// (`EEUIFMainGame` mode 0x11, handler `FUN_00659a3b`) turns Escape into
/// `EEUIEndCinematicModeEvent`, which sends `EEMEndCinematic` (0x9d), whose `Execute` calls
/// `EEScenarioManager::EndCinematic` as the end-cinematic effect does
/// (`game::triggers::Triggers::end_cinematic`). Not while the game stands paused (`paused`, the
/// communications object's `+0x2d`, [`crate::network_pause::shown`]). The handler asks for
/// key 1 and only when that lookup fails for key 0x3b (F1), so F1 never skips: the lookup of
/// key 1 always succeeds. Returns whether a key was taken.
pub fn skip(
    (events, paused): (&[platform::Event], bool),
    (triggers, world): (Option<&mut game::triggers::Triggers<'_>>, &mut game::world::World<'_>),
    shown: &Presentation,
) -> bool {
    let escape = events.contains(&platform::Event::KeyDown(platform::KEY_ESCAPE)) && !paused;
    let Some(triggers) = triggers.filter(|_| escape && shown.cinematic()) else {
        return false;
    };
    assert!(shown.holds_input(), "a cinematic holds the input it skips from");
    triggers.end_cinematic(world);
    assert!(triggers.cinematic_ending() || !triggers.cinematic(), "ended or ending");
    assert!(escape && !paused, "only Escape skips, and not in a pause");
    assert!(shown.cinematic(), "skipped from a cinematic");
    true
}

/// Holds the frame's input while the presentation holds it (a cinematic, the interface coming
/// back after one): forms close, aims end, and the person's selection empties as
/// `StartCinematic` unselects every player's units, which keeps the unit information panel's
/// backgrounds hidden when the rest come back (`ShowAllBackgrounds_0064ea61` leaves out 100 and
/// 111 to 113, and 107, which the data hides). It also brings back the command panel's control
/// group and not the statistics', which the cinematic so closes. Escape is the caller's, before this.
/// Returns whether the input was held, in which case the caller acts on none of it.
///
/// The election of a new host empties the selection as well (`EEAServerMigration::Execute`
/// 0040529a copies the emptied group to the interface's, `player+0x9c0`), and holds nothing.
pub fn hold_input(
    world: &mut game::world::World<'_>,
    (camera, selection, session): (
        &view::scene::Camera,
        &mut crate::select::Selection,
        &mut crate::session::Session,
    ),
    size: (u32, u32),
) -> bool {
    if core::mem::take(&mut session.unselect) && !selection.selected.is_empty() {
        selection.selected.clear();
        selection.handle_all(&[], world, camera, size);
        assert!(selection.selected.is_empty(), "unselected");
    }
    if !session.presentation.holds_input() {
        return false;
    }
    session.open = None;
    session.aim = None;
    session.statistics = false;
    if session.presentation.cinematic() && !selection.selected.is_empty() {
        selection.selected.clear();
        selection.handle_all(&[], world, camera, size);
    }
    assert!(session.open.is_none() && session.aim.is_none(), "nothing open while held");
    assert!(!session.presentation.cinematic() || selection.selected.is_empty(), "unselected");
    true
}

/// Leaving a game for the post-game summary, as the options form's Exit does once its question
/// is answered Yes: the original's `OnExitGame` (005d0b4f) leaves through `EEExitGame`
/// (00663432) and `EEUserInterface::CancelGame` (0065fb7c), whose `LeaveMap` (0065fa2f) shuts
/// the world down (`EEWorld::Shutdown`, which makes the statistics records) and swaps in the
/// summary (`dbuiforms` 25), except that with a single record it only pops back to the menus
/// **[likely: the records are the players' in the game, the world's slot not among them]**.
///
/// `CancelGame` destroys the communications object before it leaves the map, so a game over the
/// network is left first: the statistics draw from the world's own generator
/// (`World::summarize`), and a peer that ran on behind them would answer the next checksum with
/// a world nobody else has. No tick runs after them ([`crate::triggers::advance`]).
///
/// Returns whether the summary opened; otherwise the game simply leaves.
pub fn leave_for_summary(
    world: &mut game::world::World<'_>,
    selection: &mut crate::select::Selection,
    session: &mut crate::session::Session,
) -> bool {
    let players = (1..game::world::PLAYER_COUNT_MAX)
        .filter_map(|n| u8::try_from(n).ok())
        .filter(|n| world.player(*n).is_some())
        .count();
    if players <= 1 || session.summary.is_some() {
        return false;
    }
    session.network = None; // Leaves as it is dropped.
    selection.outbox = None;
    let (tick, shown) = (world.tick(), session.presentation.now_ms());
    // The starting resources are the game's preset (`GetStartingResources_00526bc1`).
    let record = world.summarize(selection.player, session.starting);
    let people = record.records().filter(|r| r.player != 0 && r.human).count();
    let last = session.options.extra.number(crate::kept_options::SUMMARY_TAB);
    let alone = world.scenario_game() && people <= 1;
    session.summary = Some(crate::summary::Screen::open(alone, last));
    session.record = Some(record);
    assert!(session.summary.is_some() && session.record.is_some(), "the summary and its data");
    assert!(players > 1, "a game of several players");
    assert!(session.network.is_none(), "nobody to tell of this world");
    assert_eq!(world.tick(), tick, "the statistics take no time");
    assert_eq!(session.presentation.now_ms(), shown, "the clock stands with the world");
    true
}

#[cfg(test)]
mod tests {
    use super::{FLASH_ATTACK_MS, FLASH_FLARE_MS, Presentation, RAMP_MS};
    use std::time::Duration;

    fn at(ms: u64) -> Duration {
        Duration::from_millis(ms)
    }

    /// A cinematic hides the interface and takes the input and camera at once; the band closes
    /// over three seconds; at its end the band opens over three more, and only then does the
    /// interface come back and the input with it.
    #[test]
    fn a_cinematic_takes_the_interface_and_gives_it_back() {
        let mut shown = Presentation::new();
        shown.set_time(at(1000));
        shown.set_cinematic(true);
        assert!(!shown.interface_shown() && shown.holds_input() && shown.holds_camera());
        assert_eq!(shown.letterbox.at(1000), 1.0, "the band starts open");
        shown.set_time(at(1000 + RAMP_MS / 2));
        assert!((shown.letterbox.at(shown.now_ms()) - 0.5).abs() < 1.0e-6, "half closed");
        shown.set_time(at(1000 + RAMP_MS));
        assert_eq!(shown.letterbox.at(shown.now_ms()), 0.0, "closed");
        shown.set_time(at(10_000));
        shown.set_cinematic(false);
        assert!(!shown.holds_camera(), "the camera comes back at once");
        assert!(shown.holds_input() && !shown.interface_shown(), "the input with the band");
        shown.set_time(at(10_000 + RAMP_MS));
        assert!(shown.interface_shown() && !shown.holds_input(), "the band open, all back");
    }

    /// The camera is saved as a cinematic begins and put back as it ends; a camera move glides
    /// there over its seconds, and a move of no seconds cuts.
    #[test]
    fn the_camera_moves_and_comes_back() {
        let mut camera = view::scene::Camera::top_down((10.0, 20.0, 0.0), 1.0);
        let mut shown = Presentation::new();
        shown.set_cinematic(true);
        shown.move_camera((30.0, 40.0), 2);
        shown.direct(&mut camera, None);
        assert_eq!((camera.target.0, camera.target.1), (10.0, 20.0), "the glide starts here");
        shown.set_time(at(1000));
        shown.direct(&mut camera, None);
        assert_eq!((camera.target.0, camera.target.1), (20.0, 30.0), "half way at one second");
        shown.move_camera((50.0, 60.0), 0);
        shown.direct(&mut camera, None);
        assert_eq!((camera.target.0, camera.target.1), (50.0, 60.0), "a cut");
        shown.set_cinematic(false);
        shown.direct(&mut camera, None);
        assert_eq!((camera.target.0, camera.target.1), (10.0, 20.0), "back where it began");
    }

    /// Fades move the light over three seconds. Ending a cinematic in the dark leaves the light
    /// alone while the band opens, then lights the scene at once (`FUN_005a1c33`). The
    /// minimap's flash comes with an announcement, not a flare's event, takes the last point
    /// announced, alternates its colours a frame at a time and lasts an attack's ten seconds
    /// (`FlashMiniMapAt_0055f255`).
    #[test]
    fn fades_and_flares_run_their_time() {
        let mut shown = Presentation::new();
        shown.set_cinematic(true);
        shown.fade(false);
        shown.set_time(at(RAMP_MS));
        assert_eq!(shown.brightness.at(shown.now_ms()), 0.0, "faded out");
        shown.fade(true);
        shown.set_time(at(RAMP_MS * 3 / 2));
        assert!((shown.brightness.at(shown.now_ms()) - 0.5).abs() < 1.0e-6, "half way in");
        shown.fade(false);
        shown.set_time(at(RAMP_MS * 3));
        assert_eq!(shown.brightness.at(shown.now_ms()), 0.0, "dark again");
        shown.set_cinematic(false);
        shown.set_time(at(RAMP_MS * 3 + RAMP_MS - 1));
        assert_eq!(shown.brightness.at(shown.now_ms()), 0.0, "dark while the band opens");
        shown.set_time(at(RAMP_MS * 4));
        assert_eq!(shown.brightness.at(shown.now_ms()), 1.0, "lit at once when it is open");
        assert!(shown.interface_shown(), "with the interface back");
        assert!(shown.take_recentre(), "the pointer to the middle");
        assert!(!shown.take_recentre(), "once");
        shown.flare((5.0, 5.0));
        assert!(shown.flash().is_none(), "a flare's event alone does not flash");
        shown.flash_at((5.0, 5.0), FLASH_FLARE_MS);
        assert_eq!(shown.flash().map(|f| f.1), Some(true), "red first");
        shown.set_time(at(RAMP_MS * 4 + 50));
        assert_eq!(shown.flash().map(|f| f.1), Some(false), "untinted a frame on");
        shown.flash_at((7.0, 8.0), FLASH_ATTACK_MS);
        assert_eq!(shown.flash().map(|f| f.0), Some((7.0, 8.0)), "the last announced point");
        shown.set_time(at(RAMP_MS * 4 + 50 + FLASH_ATTACK_MS - 1));
        assert!(shown.flash().is_some(), "an attack's ten seconds");
        shown.set_time(at(RAMP_MS * 4 + 50 + FLASH_ATTACK_MS));
        assert!(shown.flash().is_none(), "then off");
    }

    /// Scenario messages show one at a time, each for its time, in normal play as in a
    /// cinematic. Starting a cinematic drops normal play's messages, and ending it drops the
    /// rest of its own.
    #[test]
    fn messages_take_their_turns() {
        let mut shown = Presentation::new();
        shown.queue_message("one", 2, None);
        shown.queue_message("two", 0, None);
        assert_eq!(shown.message().map(|m| m.0), Some("one"), "the first shows");
        assert_eq!(shown.take_begun(), ["one"], "the history takes a message as it shows");
        shown.set_time(at(1999));
        assert_eq!(shown.message().map(|m| m.0), Some("one"), "for its two seconds");
        shown.set_time(at(2000));
        assert_eq!(shown.message().map(|m| m.0), Some("two"), "then the next");
        assert_eq!(shown.take_begun(), ["two"], "and then the next");
        assert_eq!(super::message_ms("two", 0), super::MESSAGE_MS_MIN, "a short line's least");
        shown.set_time(at(2000 + super::MESSAGE_MS_MIN));
        assert!(shown.message().is_none(), "and then nothing");
        shown.queue_message("before", 5, None);
        shown.set_cinematic(true);
        shown.set_time(at(10_000));
        shown.queue_message("held", 1, None);
        shown.queue_message("in the cinematic", 1, None);
        assert_eq!(shown.message().map(|m| m.0), Some("held"), "the cinematic's own");
        shown.set_cinematic(false);
        assert!(shown.message().is_none(), "dropped at its end");
        shown.set_time(at(11_000));
        assert!(shown.message().is_none(), "and the rest of its messages with it");
    }

    /// A message with a voice shows for the voice's length plus 300 ms, and its voice is handed
    /// out to start when the message shows, not before; a played sound is handed out at once.
    #[test]
    fn voices_start_with_their_messages() {
        let mut shown = Presentation::new();
        shown.queue_message("first", 0, Some(("one.mp3", 2000)));
        shown.queue_message("second", 0, Some(("two.mp3", 1000)));
        assert_eq!(shown.take_sounds(), ["one.mp3"], "the first speaks as it shows");
        shown.set_time(at(2299));
        assert!(shown.take_sounds().is_empty(), "the second waits");
        shown.set_time(at(2000 + super::VOICE_EXTRA_MS));
        assert_eq!(shown.message().map(|m| m.0), Some("second"), "after 2300 ms");
        assert_eq!(shown.take_sounds(), ["two.mp3"], "and speaks then");
        shown.play("drum.wav");
        assert_eq!(shown.take_sounds(), ["drum.wav"], "a played sound at once");
    }

    /// The game's end keeps the interface, the input and the camera (`EndGame_00545d2a` hides
    /// nothing; the win/lose label says the result); the first word stands.
    #[test]
    fn the_end_keeps_the_interface() {
        let mut shown = Presentation::new();
        shown.end(true);
        shown.end(false);
        assert_eq!(shown.over, Some(true), "the first word stands");
        assert!(!shown.holds_input() && !shown.holds_camera() && shown.interface_shown());
        assert!(!shown.headline.is_empty(), "the label's words");
    }
}
