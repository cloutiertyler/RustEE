//! The civilization timer (`notes/network_messages.md` 8.1): in a network game a person may buy
//! civilization bonuses during the first five minutes (`EEGameOptions::CanBuyCivilization`
//! 00524ebb: not the scenario editor's test play, `EEUIManager+0x13c`, and the options' `+0x409`
//! clear: no scenario's game, `crate::scenario_game`). The host alone keeps the time.
//!
//! **The timer** (`EEPhysics::UpdateCivilizationTimer_0054778a`), run in every physics tick
//! after the pending units join the active list and before the wind, while its flag
//! `EEPhysics+0xe3` holds (set by the physics' reset `FUN_0054650e`; saved with `+0xe4` and
//! `+0xe5` by `FUN_0054664b` and loaded by `FUN_0054744b`):
//!
//! - With no network (`DAT_0091984c` null) or on a peer that is not the host (its slot
//!   `0x10`, "is server", false), the flag is cleared: only the host's timer runs on.
//! - On the host, when a civilization cannot be bought, the flag is cleared too.
//! - Otherwise it compares the integer clock (`EEPhysics+0xd0`, after this tick's advance) with
//!   three times: past 300 000 ms (`FUN_00667d48`) the flag is cleared and the end is sent;
//!   else past 270 000 ms (`FUN_00667d54`) with `+0xe5` clear, `+0xe5` is set and a warning
//!   sent; else past 240 000 ms (`FUN_00667d4e`) with `+0xe4` clear, `+0xe4` is set and a
//!   warning sent. One message a tick at most, and only "past": at 50 ms a tick the first
//!   warning goes in the tick whose clock reads 240 050.
//!
//! The message is `EEMCivTimerExpired` (0xa7, made by `FUN_00547e2d` with its byte `+0x10`: 1 a
//! warning, 0 the end), sent to everyone (`vcall 0x18` with 0xff) as the host's own input, so it
//! runs in a later communications tick on every peer. It makes no draw.
//!
//! **Its `Execute`** (004b4f9c) acts for the local person only, and only while that person has
//! not closed the purchase (`player+0xb46`) and is still in (`+0x467`): a warning plays sound
//! 0x3a8 (`FUN_00405a58`, `FUN_004d4a51`) and puts string 0x7c43 on the chat log
//! (`FUN_00661f79`); the end opens the Civilization Builder (`FUN_00661cf8` posts the event
//! 004b50b0, `OpenCivBuilderForm_006677da`), puts string 0x7c44 on the chat log and marks every other player's purchase closed (`+0xb45`), which only the interface reads
//! (`notes/players.md` 9, step 24). Nothing it changes is hashed, so a missed message never
//! desynchronizes a game; it closes the purchase window on time. The world keeps the messages
//! it ran for the view, like [`crate::alerts`], and whether the end came.

use crate::world::World;

/// The clock past which the purchase ends (`FUN_00667d48`).
pub const END_MS: u32 = 300_000;
/// The clocks past which the host warns (`FUN_00667d54`, `FUN_00667d4e`).
pub const SECOND_WARNING_MS: u32 = 270_000;
pub const FIRST_WARNING_MS: u32 = 240_000;

const _: () = assert!(FIRST_WARNING_MS < SECOND_WARNING_MS && SECOND_WARNING_MS < END_MS);

/// The sound a warning plays (`EEMCivTimerExpired::Execute`, `FUN_00405a58(0x3a8)`).
pub const WARNING_SOUND: u16 = 0x3a8;
/// The chat log's strings of a warning and of the end.
pub const WARNING_STRING: u16 = 0x7c43;
pub const END_STRING: u16 = 0x7c44;

/// The messages one physics tick can leave unsent at most: a game loaded past 4:30 sends the
/// second warning, then the first in the next tick, then the end once past 5:00.
pub const OUTBOX_MAX: usize = 3;
/// The messages run that the world keeps for the view.
pub const EXPIRIES_MAX: usize = 4;

/// One message run: its tick and whether it was a warning (else the end).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Expiry {
    pub tick: u32,
    pub warning: bool,
}

/// The timer's flags (`EEPhysics+0xe3..+0xe5`), the messages the host has yet to send, and
/// the messages run, for the view.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CivilizationTimer {
    /// `+0xe3`: the timer runs.
    pub(crate) running: bool,
    /// `+0xe4`, `+0xe5`: the warnings at 4:00 and 4:30 were sent.
    pub(crate) first_warned: bool,
    pub(crate) second_warned: bool,
    /// The peer is the network game's host (`DAT_0091984c`'s "is server"); set by its caller,
    /// never saved. Off, the timer stops in its first tick, as in a single-player game.
    pub(crate) hosting: bool,
    /// The messages to send, warnings as `true`, oldest first.
    outbox: [bool; OUTBOX_MAX],
    outbox_count: u8,
    /// The messages run, a ring, and how many ever.
    expiries: [Expiry; EXPIRIES_MAX],
    expiry_count: u32,
    /// The end ran: the purchase is closed (`+0xb45` on every other player).
    pub(crate) ended: bool,
}

impl Default for CivilizationTimer {
    fn default() -> CivilizationTimer {
        CivilizationTimer {
            running: true,
            first_warned: false,
            second_warned: false,
            hosting: false,
            outbox: [false; OUTBOX_MAX],
            outbox_count: 0,
            expiries: [Expiry::default(); EXPIRIES_MAX],
            expiry_count: 0,
            ended: false,
        }
    }
}

impl CivilizationTimer {
    /// The three saved flags as one byte: `+0xe3`, `+0xe4`, `+0xe5` in bits 0 to 2.
    pub fn flags(&self) -> u8 {
        let flags = u8::from(self.running)
            | (u8::from(self.first_warned) << 1)
            | (u8::from(self.second_warned) << 2);
        assert!(flags < 8, "three bits");
        flags
    }

    /// The flags back from [`CivilizationTimer::flags`]; `None` for a byte with other bits.
    pub fn with_flags(mut self, flags: u8) -> Option<CivilizationTimer> {
        if flags >= 8 {
            return None;
        }
        self.running = flags & 1 != 0;
        self.first_warned = flags & 2 != 0;
        self.second_warned = flags & 4 != 0;
        assert_eq!(self.flags(), flags, "the same bits");
        Some(self)
    }

    /// Whether the end ran (the purchase is closed).
    pub fn ended(&self) -> bool {
        self.ended
    }

    /// The messages run after the first `seen` (as [`CivilizationTimer::run_count`] counts
    /// them), oldest first; those overwritten since are lost.
    pub fn expiries_since(&self, seen: u32) -> impl Iterator<Item = &Expiry> {
        let ring = u32::try_from(EXPIRIES_MAX).expect("small");
        let first = seen.min(self.expiry_count).max(self.expiry_count.saturating_sub(ring));
        assert!(self.expiry_count - first <= ring, "a bounded ring");
        (first..self.expiry_count).map(move |n| &self.expiries[crate::map::index(n % ring)])
    }

    /// How many messages ran since the world began.
    pub fn run_count(&self) -> u32 {
        self.expiry_count
    }

    /// Queues a message for the host to send; a full outbox (never, by [`OUTBOX_MAX`]) keeps
    /// the oldest.
    fn send(&mut self, warning: bool) {
        assert!(self.hosting, "only the host sends");
        let count = usize::from(self.outbox_count);
        if count < OUTBOX_MAX {
            self.outbox[count] = warning;
            self.outbox_count += 1;
        }
        assert!(usize::from(self.outbox_count) <= OUTBOX_MAX, "a bounded outbox");
    }
}

impl World<'_> {
    /// Marks this peer as the network game's host, whose timer runs on (`DAT_0091984c`'s
    /// slot `0x10`); a guest's or a single player's stops in its first tick. Not saved: the
    /// session sets it, as the original's role comes from its network object.
    pub fn set_hosting(&mut self, hosting: bool) {
        self.civilization_timer.hosting = hosting;
        assert_eq!(self.civilization_timer.hosting, hosting);
    }

    /// The civilization timer (`crate::civilization_timer`).
    pub fn civilization_timer(&self) -> &CivilizationTimer {
        &self.civilization_timer
    }

    /// The timer's flags as a file's multiplayer chunk holds them (`+0xe3..+0xe5`, loaded by
    /// `FUN_0054744b`); a byte other than 0 or 1 counts as set, as the original tests it.
    pub(crate) fn resume_civilization_timer(&mut self, [running, first, second]: [u8; 3]) {
        let flags = u8::from(running != 0) | u8::from(first != 0) << 1 | u8::from(second != 0) << 2;
        let timer = self.civilization_timer.with_flags(flags).expect("three bits");
        self.civilization_timer = timer;
        assert_eq!(self.civilization_timer.flags(), flags, "the file's flags");
    }

    /// The timer's flags as the multiplayer chunk holds them (`EEPhysics::Save`).
    pub(crate) fn civilization_timer_bytes(&self) -> [u8; 3] {
        let timer = &self.civilization_timer;
        let bytes = [timer.running, timer.first_warned, timer.second_warned].map(u8::from);
        assert!(bytes.iter().all(|b| *b <= 1), "flags");
        bytes
    }

    /// One physics tick of the timer (`EEPhysics::UpdateCivilizationTimer_0054778a`), on the
    /// clock this tick advanced, while it runs.
    pub(crate) fn update_civilization_timer(&mut self) {
        if !self.civilization_timer.running {
            return;
        }
        let now = self.now_milliseconds();
        let can_buy = self.can_buy_civilization();
        let timer = &mut self.civilization_timer;
        // The original also sets the civilization builder's button blinking here, which is the
        // interface's.
        if !timer.hosting || !can_buy {
            timer.running = false;
            return;
        }
        let sent_before = timer.outbox_count;
        if END_MS < now {
            timer.running = false;
            timer.send(false);
        } else if SECOND_WARNING_MS < now && !timer.second_warned {
            timer.second_warned = true;
            timer.send(true);
        } else if FIRST_WARNING_MS < now && !timer.first_warned {
            timer.first_warned = true;
            timer.send(true);
        }
        assert!(timer.outbox_count <= sent_before + 1, "one message a tick at most");
        assert!(timer.running || END_MS < now, "only the end stops a host's timer");
    }

    /// The timer's messages the host has to send, oldest first, as `true` for a warning; the
    /// caller sends each as an `EEMCivTimerExpired` input of its own.
    pub fn take_civilization_timer_messages(&mut self) -> ([bool; OUTBOX_MAX], usize) {
        let timer = &mut self.civilization_timer;
        let count = usize::from(timer.outbox_count);
        assert!(count <= OUTBOX_MAX, "a bounded outbox");
        assert!(count == 0 || timer.hosting, "only a host's timer sends");
        timer.outbox_count = 0;
        (timer.outbox, count)
    }

    /// An `EEMCivTimerExpired` run (`Execute` 004b4f9c): kept for the view, which plays the
    /// warning's sound and shows the strings to a person still in; the end closes the purchase.
    pub(crate) fn civilization_timer_expired(&mut self, warning: bool) {
        let tick = self.tick();
        let timer = &mut self.civilization_timer;
        let ring = u32::try_from(EXPIRIES_MAX).expect("small");
        let at = crate::map::index(timer.expiry_count % ring);
        timer.expiries[at] = Expiry { tick, warning };
        timer.expiry_count = timer.expiry_count.wrapping_add(1);
        timer.ended |= !warning;
        assert_eq!(timer.expiries[at].warning, warning, "kept");
        assert!(warning || timer.ended, "the end closes the purchase");
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;

    /// Runs `world` until its clock passes `ms`, collecting the host's messages by tick.
    fn run_until(world: &mut World<'_>, ms: u32) -> std::vec::Vec<(u32, bool)> {
        let mut sent = std::vec::Vec::new();
        while world.now_milliseconds() <= ms {
            world.step();
            let (messages, count) = world.take_civilization_timer_messages();
            sent.extend(messages[..count].iter().map(|w| (world.tick(), *w)));
        }
        sent
    }

    /// The host's timer warns once past 4:00 and once past 4:30, and ends past 5:00, each in the
    /// first tick whose advanced clock is beyond the time (`FUN_0054778a`'s strict compares),
    /// then stops; the flags are those `EEPhysics` saves.
    #[test]
    fn the_host_warns_twice_then_ends_the_purchase() {
        let mut fixture = crate::world::tests::Fixture::new();
        let world = &mut fixture.world(5);
        world.set_hosting(true);
        assert_eq!(world.civilization_timer().flags(), 1, "running from the start");
        let sent = run_until(world, END_MS);
        // At 50 ms a tick the clock reads 50·k after tick k.
        assert_eq!(sent, [(4801, true), (5401, true), (6001, false)]);
        let timer = world.civilization_timer();
        assert_eq!(timer.flags(), 0b110, "stopped, both warnings sent");
        assert!(!timer.ended(), "the messages have not run yet");
        world.step();
        assert_eq!(world.take_civilization_timer_messages().1, 0, "nothing more");
    }

    /// A guest's or a single player's timer stops in its first tick and sends nothing; so does
    /// the scenario editor's test play on a host.
    #[test]
    fn only_a_host_outside_the_editor_keeps_time() {
        for (hosting, editor) in [(false, false), (true, true)] {
            let mut fixture = crate::world::tests::Fixture::new();
            let world = &mut fixture.world(5);
            world.set_hosting(hosting);
            world.set_editor_test_play(editor);
            world.step();
            assert_eq!(world.civilization_timer().flags(), 0, "stopped");
            assert!(run_until(world, END_MS).is_empty(), "never sends");
        }
    }

    /// A timer loaded past 4:30 with no warning sent sends the second warning, then the first in
    /// the next tick (the original's `else` reaches 4:00 only once 4:30's flag is set).
    #[test]
    fn a_late_timer_sends_both_warnings_in_turn() {
        let mut fixture = crate::world::tests::Fixture::new();
        let world = &mut fixture.world(5);
        while world.now_milliseconds() <= SECOND_WARNING_MS {
            world.step();
        }
        world.civilization_timer = CivilizationTimer::default().with_flags(1).expect("flags");
        world.set_hosting(true);
        world.step();
        assert_eq!(world.civilization_timer().flags(), 0b101, "the second warning first");
        world.step();
        assert_eq!(world.civilization_timer().flags(), 0b111, "then the first");
        let (messages, count) = world.take_civilization_timer_messages();
        assert_eq!(&messages[..count], [true, true]);
        assert_eq!(CivilizationTimer::default().with_flags(8), None, "three bits only");
    }

    /// A message run is kept for the view; the end closes the purchase.
    #[test]
    fn the_messages_run_are_kept_for_the_view() {
        let mut fixture = crate::world::tests::Fixture::new();
        let world = &mut fixture.world(5);
        world.civilization_timer_expired(true);
        assert!(!world.civilization_timer().ended());
        world.civilization_timer_expired(false);
        assert!(world.civilization_timer().ended());
        let kept: std::vec::Vec<bool> =
            world.civilization_timer().expiries_since(0).map(|e| e.warning).collect();
        assert_eq!(kept, [true, false]);
        assert_eq!(world.civilization_timer().expiries_since(1).count(), 1);
    }
}
