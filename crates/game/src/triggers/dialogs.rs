//! The scenario's dialog messages (`EESMDialogMessage`, the manager's `+0x148` queue;
//! `notes/triggers.md` 4.4.1): media kind 2's messages for the person wait their turn here and
//! show one at a time, and a cinematic does not end while one is showing or waiting.
//!
//! The message itself is presentation, which the view shows; what the simulation keeps is the
//! timing that gates game kind 5 (End Cinematic): `EESMEffect::Execute` ends the cinematic only
//! when nothing shows (`+0x237`) and the queue is empty (`DialogMessageCount_005b47a8`), and
//! otherwise leaves the effect queued to try again on the next pass
//! (`SetPendingEffectFlag_005a437b`).

use super::{Effect, Pick, Triggers};
use crate::world::World;

/// The most messages waiting at once; past it the game stops, for the original's queue grows. A
/// message queued twice a second and shown for seconds fills it in ten hours.
pub const DIALOG_COUNT_MAX: usize = 1 << 16;
/// What a voiced message adds to its voice's length (`EEUIFMainGame::ShowMessage_0064e711`).
pub const VOICE_EXTRA_MILLISECONDS: u32 = 300;

const _: () = assert!(DIALOG_COUNT_MAX >= 16);

/// One queued message (the 64-byte `EESMDialogMessage`): the effect that queued it (its text
/// and sound are the effect's), how long it shows, whether a cinematic trigger queued it
/// (`+0x3c`), and the unit the camera may go to (`+0x38`, 0 for none).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Dialog {
    pub effect: u32,
    pub milliseconds: u32,
    pub cinematic: bool,
    pub unit: u32,
}

/// How many wait in the queue (`Storage::dialogs`) and what shows now.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Dialogs {
    pub(super) count: u32,
    /// The clock when the message showing is done (`+0x237` set, and the label's timer
    /// running); `None` when nothing shows.
    pub(super) showing_until_ms: Option<f32>,
}

impl Triggers<'_> {
    /// The messages waiting.
    pub(super) fn waiting_dialogs(&self) -> &[Dialog] {
        assert!(crate::map::index(self.dialogs.count) <= self.storage.dialogs.len(), "bounded");
        let waiting = &self.storage.dialogs[..crate::map::index(self.dialogs.count)];
        assert_eq!(waiting.len(), crate::map::index(self.dialogs.count));
        waiting
    }

    /// Puts `dialog` at the end of the queue.
    fn push_dialog(&mut self, dialog: Dialog) {
        let (at, most) = (crate::map::index(self.dialogs.count), self.storage.dialogs.len());
        self.storage.dialogs[crate::room::place("messages waiting", at, most)] = dialog;
        self.dialogs.count += 1;
        assert_eq!(self.waiting_dialogs().last(), Some(&dialog), "at the end");
    }

    /// Whether a message shows or waits: what holds End Cinematic back.
    pub(super) fn talking(&self) -> bool {
        let talking = self.dialogs.showing_until_ms.is_some() || self.dialogs.count > 0;
        assert!(talking || self.waiting_dialogs().is_empty());
        talking
    }

    /// Drops the waiting messages whose cinematic flag is `cinematic`, keeping the others in
    /// order: Start Cinematic drops the others' (005a1cda), End Cinematic the cinematic's own
    /// (005a18d0). Both hide the label (message 0x432), which ends the message showing.
    pub(super) fn drop_dialogs(&mut self, cinematic: bool) {
        let count = crate::map::index(self.dialogs.count);
        let mut kept = 0usize;
        for at in 0..count {
            let dialog = self.storage.dialogs[at];
            if dialog.cinematic != cinematic {
                self.storage.dialogs[kept] = dialog;
                kept += 1;
            }
        }
        self.dialogs.count = u32::try_from(kept).expect("fewer than were queued");
        self.dialogs.showing_until_ms = None;
        assert!(kept <= count, "only dropped");
        assert!(self.waiting_dialogs().iter().all(|d| d.cinematic != cinematic), "none left");
    }
}

impl Triggers<'_> {
    /// Media kind 2 for the person (`EESMEffect::Execute`, the message branch): when the
    /// effect's players include a human, its object is resolved (`EESMObject::Resolve(0)`,
    /// which may draw and freeze, as for any query) and the message is queued
    /// (`QueueDialogMessage_0059fdf2`) with the object's first unit, how long it shows, and the
    /// queuing trigger's cinematic flag. The original does this for the local player only;
    /// the port for the humans the scenario's setup names **[port: the same in single player]**.
    pub(super) fn queue_dialog(
        &mut self,
        index: u32,
        cinematic: bool,
        world: &mut World<'_>,
    ) -> u32 {
        let effect = self.storage.effects[crate::map::index(index)];
        assert!(effect.category == 4 && effect.kind == 2, "a message");
        let players = self.players(effect.media_players, world, Pick::One).mask;
        let people = players & self.setup.humans;
        if people == 0 {
            return players;
        }
        let (_, listed) = self.resolve(effect.object, world);
        let unit = if listed > 0 {
            world.units()[crate::map::index(self.storage.scratch[0])].id
        } else {
            0
        };
        let dialog = Dialog { effect: index, milliseconds: shown_for(&effect), cinematic, unit };
        self.push_dialog(dialog);
        assert!(self.talking(), "it waits");
        assert!(people & !players == 0, "the people are of the players");
        players
    }

    /// Puts a saved game's waiting message back in the queue (`LoadDialogMessages_005a5cf2`):
    /// effect `index`'s, with the unit and cinematic flag it was queued with.
    pub fn requeue(&mut self, index: u32, (unit, cinematic): (u32, bool)) {
        let effect = self.storage.effects[crate::map::index(index)];
        assert!(effect.category == 4 && effect.kind == 2, "a message");
        let dialog = Dialog { effect: index, milliseconds: shown_for(&effect), cinematic, unit };
        self.push_dialog(dialog);
        assert!(self.talking(), "it waits");
    }

    /// Shows the next message (`ShowNextDialogMessage_005a45ca`): whatever showed is done;
    /// outside a cinematic the first waiting shows, in one the first a cinematic trigger
    /// queued, and it leaves the queue. Returns it, or `None` when none may show.
    pub(super) fn show_next_dialog(&mut self) -> Option<Dialog> {
        self.dialogs.showing_until_ms = None;
        let cinematic = self.cinematic;
        let found = self.waiting_dialogs().iter().position(|d| !cinematic || d.cinematic)?;
        let dialog = self.storage.dialogs[found];
        let count = crate::map::index(self.dialogs.count);
        self.storage.dialogs.copy_within(found + 1..count, found);
        self.dialogs.count -= 1;
        self.dialogs.showing_until_ms = Some(self.clock_ms + dialog.milliseconds as f32);
        assert!(!cinematic || dialog.cinematic, "a cinematic shows only its own");
        assert!(crate::map::index(self.dialogs.count) < count, "it left the queue");
        Some(dialog)
    }

    /// Escape over the game with no mode under way (`EEUIEMGCancelUpdateState` 00649fee posts
    /// thread message 0x508, `EEPhysics::HandleMessage` 00546b26): the message showing ends and
    /// the next shows, as when its time runs out. Returns whether another shows.
    pub fn skip_dialog(&mut self) -> bool {
        let waited = self.dialogs.count;
        let shown = self.show_next_dialog().is_some();
        assert_eq!(shown, self.dialogs.showing_until_ms.is_some(), "a message has its time");
        assert!(self.dialogs.count + u32::from(shown) == waited, "one leaves the queue");
        shown
    }

    /// The dialog step at the head of each tick (`UpdateTriggers` 005a1ed2): a message whose
    /// time is up ends, and the next shows (the label's end posts 0x508, whose handler calls
    /// `ShowNextDialogMessage`); with nothing showing, a waiting message shows.
    pub(super) fn step_dialogs(&mut self) {
        if self.dialogs.showing_until_ms.is_some_and(|until| self.clock_ms >= until) {
            self.show_next_dialog();
        }
        if self.dialogs.count > 0 && self.dialogs.showing_until_ms.is_none() {
            self.show_next_dialog();
        }
        assert!(self.dialogs.showing_until_ms.is_none_or(|u| u.is_finite()), "a time");
        assert!(crate::map::index(self.dialogs.count) <= self.storage.dialogs.len(), "bounded");
    }

    /// The messages waiting, in order, and when the one showing is done (for a view or a
    /// test).
    pub fn dialogs(&self) -> (&[Dialog], Option<f32>) {
        let waiting = self.waiting_dialogs();
        assert!(waiting.len() <= self.storage.dialogs.len());
        assert!(self.dialogs.showing_until_ms.is_none_or(|u| u >= 0.0), "a clock time");
        (waiting, self.dialogs.showing_until_ms)
    }

    /// Tells the triggers how long the voice of each message is, in milliseconds, which the
    /// simulation cannot read: the caller measures the effect's sound file (`Sounds\<+0xa0>`).
    /// A voiced message shows for its voice and 300 ms more; one without, for its seconds
    /// (`EEUIFMainGame::ShowMessage_0064e711`). Every peer must be told the same.
    pub fn set_voice_milliseconds(&mut self, effect: u32, milliseconds: u32) {
        let Some(found) = self.storage.effects.get_mut(crate::map::index(effect)) else {
            return;
        };
        found.voice_milliseconds = Some(milliseconds.min(3_600_000));
        assert!(found.voice_milliseconds.is_some(), "set");
        assert!(effect > 0, "the built-in effect has no voice");
    }
}

/// How long a message shows: its voice and 300 ms, or without one its seconds (`+0x140`, times
/// 1000 in `int` as the original multiplies).
fn shown_for(effect: &Effect) -> u32 {
    let shown = match effect.voice_milliseconds {
        Some(voice) => voice.saturating_add(VOICE_EXTRA_MILLISECONDS),
        None => effect.message_seconds.wrapping_mul(1000),
    };
    assert!(effect.voice_milliseconds.is_none_or(|_| shown >= VOICE_EXTRA_MILLISECONDS));
    assert!(effect.category == 4, "a media effect");
    shown
}
