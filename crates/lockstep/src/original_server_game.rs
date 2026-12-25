//! The host's side of a running game (`notes/neoee_host.md` 3 to 6): the send period with
//! its
//! lag handling (`TuneForSlowNetwork` lle:100551b1), the communications tick
//! (`SendCommunicationsTick` lle:10054ab8), the checksum vote (`LogChecksumResponse`
//! lle:10054154), pauses (`PauseGame` lle:1005449f, `UnpauseGame` lle:10055789 and `Main`'s
//! wait lle:1005581d), leaving and booting (`RemovePlayerFromGameInProgress` lle:1005499e,
//! `BootAllLaggers` lle:10053ea0, `EEServer::RemovePlayer` 004c2ff7), and a migrated host's
//! wait for the others (`ProcessPendingPlayerInputs2` lle:100546ab, `EEServer::RestartGame`
//! 004c45bd).

use crate::original_engine::{self as engine, EVERYONE, Engine, FROM_HOST, Route};
use crate::original_game;
use crate::original_lobby::BLOCKS;
use crate::original_migration::{self as migration, Reconnects, Seat};
use crate::original_save::LOAD_OR_SAVE;
use crate::original_server::{
    BALLOTS, Ballot, CLIENT_SLOTS, Client, Config, DATAGRAM_BYTES_MAX, Heard, NAME_BYTES_MAX,
    Outbox, PAUSE, PRE_GAME, Parting, Phase, QUEUE_BYTES, Removal, Responses, SAVE_RETRIES_MAX,
    SAVE_RETRY_MS, SaveRequest, Sent, Server, TICK_BYTES_MAX, TICK_HEADER_BYTES, TICK_SLACK_BYTES,
    Tick, To, UNPAUSE, Vote, WAIT_RETRIES_MAX, WAIT_RETRY_MS, WAITING_INTERVAL_MS, WORLD_PLAYERS,
    Waiting, copy_text,
};

/// The lag states (`+0x1d4`): counting rounds, watching, the first resend, resending, booting
/// everyone who lags, booting the slowest to answer.
const LAG_ROUND: u8 = 0;
const LAG_WATCH: u8 = 1;
const LAG_RESEND: u8 = 2;
const LAG_RESENDING: u8 = 3;
const LAG_BOOT: u8 = 4;
const LAG_SLOWEST: u8 = 5;
/// A removal (0x2b) in the queue: the header, the slot and three flags.
const REMOVAL_BYTES: u32 = 8;
/// Resends of a late tick before the round ends (`+0x1dc` past 10), and the rounds in a game
/// before laggers are booted (`+0x1e0` reaching 2).
const LAG_TRIES_MAX: u32 = 10;
const LAG_ROUNDS_MAX: u32 = 2;
/// The most the interval between ticks grows to (`+0x1c4`, the registry's "Max CT Send
/// Interval"), and what it grows by past the slowest answer (`+0x1c8`, "Step Up").
pub const INTERVAL_MAX_MS: u32 = 2250;
const INTERVAL_UP_MS: u32 = 125;
/// Below this the interval shrinks no further, whatever the configuration's (a constant in the
/// code, lle:100555cc).
const INTERVAL_LEAST_MS: u32 = 350;
/// How often the interval may be raised to its maximum for slow answers before the slowest is
/// booted (`+0x1e4`), and the late periods since the last tick that raise it a step (`+0x1ec`).
const RAISES_MAX: u32 = 20;
const LATE_PERIODS_MAX: u32 = 10;
/// How much sooner a tick goes when the period before it did not run out: the sender waits 50 ms
/// less than the interval, and makes it good only from one timeout to the next (lle:10055d2e).
const EARLY_MS: u32 = 50;
/// How often the dump's tick goes again to a client it removed, and how many times: five seconds
/// of a bad network, well inside the 25 s after which that client gives the host up **[port]**.
pub(crate) const PARTING_PERIOD_MS: u32 = 250;
pub(crate) const PARTING_REPEATS: u8 = 20;
/// The most physics ticks a tick grants: 0xff marks a tick before the game (lle:1005539f).
const GRANT_MAX: u8 = 0xfe;
const _: () = assert!(GRANT_MAX < PRE_GAME && INTERVAL_UP_MS > EARLY_MS);

/// The mask bit of a network slot: bit `s` for client slot `s`, bit 0 for the host.
pub fn slot_bit(slot: u8) -> u16 {
    let bit = if slot == FROM_HOST { 1 } else { 1u16 << slot.min(15) };
    assert!(slot == FROM_HOST || slot <= CLIENT_SLOTS, "a slot a mask holds");
    assert_eq!(bit.count_ones(), 1, "one bit");
    bit
}

/// Time, and the send period.
impl Server<'_> {
    /// From the next tick on, `rate` physics ticks a second and `grant` of them a tick, as the
    /// original's host retunes both while the game runs (`TuneForSlowCPU`,
    /// `notes/network_messages.md` 4.3); the caller chooses when, since the port's host has no
    /// such tuning of its own.
    pub fn retune(&mut self, rate: u8, grant: u8) {
        assert!(rate > 0, "a rate of 0 divides by zero in the client");
        assert!(grant > 0 && grant < PRE_GAME, "a game tick grants ticks");
        (self.config.rate, self.config.grant) = (rate, grant);
    }

    /// Lets `elapsed_ms` pass: a waiting pause's resends, a migrated host's deadline, and the
    /// next tick when its period is up.
    pub fn elapse(&mut self, elapsed_ms: u32, out: &mut Outbox) -> Heard {
        let mut heard = Heard::default();
        self.clock_ms = self.clock_ms.wrapping_add(elapsed_ms);
        self.since_sent_ms = self.since_sent_ms.saturating_add(elapsed_ms);
        self.wait_elapse(elapsed_ms, &mut heard, out);
        self.repeat_parting(elapsed_ms, out);
        if let Some(reconnects) = self.reconnects.as_mut()
            && self.phase == Phase::Reconnecting
            && reconnects.poll(u64::from(self.clock_ms))
        {
            self.resume(&mut heard);
        }
        self.pump(&mut heard, out);
        assert!(out.count <= crate::original_server::OUTBOX_DATAGRAMS, "within the outbox");
        assert!(self.queued <= QUEUE_BYTES, "within the queue");
        heard
    }

    /// One send period when it is due (`NESynchronousServer::Send` lle:10055d2e): from tick
    /// [`crate::original_server::CHECKSUM_FIRST`] on, every tick may ask for a checksum.
    pub(crate) fn pump(&mut self, heard: &mut Heard, out: &mut Outbox) {
        self.send_farewells(out);
        let at_once = core::mem::take(&mut self.answered_all) && self.last_number.is_none();
        if at_once {
            // Everyone has answered what held the ticks back: the next goes without waiting for
            // its time, and asks for no checksum, unless it is the last of a host removed from its
            // game, whose clients answer with that alone ([`Server::reported_last`]).
            self.since_sent_ms = EARLY_MS;
            self.period(self.host_gone, heard, out);
            self.holding = false;
            return;
        }
        if self.since_sent_ms < self.interval_ms {
            return;
        }
        // The next is due an interval after this one was, however late this one goes.
        self.since_sent_ms = (self.since_sent_ms - self.interval_ms).min(self.interval_ms);
        if let Some(last) = self.last_number {
            // The host is gone for everyone who has this tick; nothing follows it.
            let owing = self.sent.map_or(0, |s| s.missing());
            assert!(self.sent.is_some_and(|s| s.number == last), "the last tick is kept");
            self.resend(owing, out);
            return;
        }
        let due = self.next_number >= self.next_checksum;
        if due {
            self.next_checksum = self.next_number + 1;
        }
        self.period(due, heard, out);
        assert!(self.since_sent_ms <= self.interval_ms.max(EARLY_MS), "the period starts again");
    }

    /// `SendCommunicationsTick(due, true)`: the lag handling first (skipped while a vote's
    /// removals are pending), else a keep-alive; a waiting pause goes out; then the tick.
    fn period(&mut self, due: bool, heard: &mut Heard, out: &mut Outbox) {
        let everyone = Route { for_slot: EVERYONE, from_slot: FROM_HOST };
        let held = self.out_of_sync.is_none() && {
            let go = self.tune(heard, out);
            self.report_laggers(heard, out);
            !go
        };
        if held {
            self.holding = true;
            let mut alive = [0u8; 4];
            let length = engine::encode(everyone, &Engine::ServerIsAlive, &mut alive);
            out.push(To::Slots(self.slots()), &alive[..crate::index(length.expect("4 bytes"))]);
            return;
        }
        if self.pending.is_some() && self.waiting.is_none() {
            self.start_wait(out);
        }
        // A save request goes on its own before the tick, which then grants nothing, so every
        // peer saves before the next physics tick (`SendCommunicationsTick` takes the waited
        // message before it builds the tick).
        if self.waiting.is_none() && self.pending_save.is_some() {
            self.start_save_wait(heard, out);
        }
        let processing = self.waiting.is_some();
        let ticks = match self.phase {
            Phase::Running if self.out_of_sync.is_none() && !processing => self.granted(),
            Phase::Running | Phase::Paused => 0,
            _ if processing => 0,
            _ => PRE_GAME,
        };
        if self.phase < Phase::Running && self.slots() != 0 {
            self.ping(out);
        }
        let checksum = ((due && ticks != 0) || self.out_of_sync.is_some()) && self.more_than_one;
        let dump = self.out_of_sync.is_some();
        let before = self.sent.filter(|sent| sent.missing() != 0);
        self.send_tick(ticks, checksum, dump, !processing, heard, out);
        if let Some(marked) = self.out_of_sync.take() {
            self.part(marked, before, out);
            self.remove_out_of_sync(marked, heard);
        }
        assert!(self.out_of_sync.is_none(), "removed after the dump's tick");
    }

    /// The connection check (0x29) with the host's clock, every 3 s before the game.
    fn ping(&mut self, out: &mut Outbox) {
        if !migration::ping_due(self.last_ping_ms, self.clock_ms) {
            return;
        }
        self.last_ping_ms = self.clock_ms;
        let check = Engine::ConnectionCheck { time: self.clock_ms };
        let mut bytes = [0u8; 8];
        let route = Route { for_slot: EVERYONE, from_slot: EVERYONE };
        let length = engine::encode(route, &check, &mut bytes).expect("8 bytes");
        out.push(To::Slots(self.slots()), &bytes[..crate::index(length)]);
        assert_eq!(length, 8, "a header and the time");
        assert!(self.last_ping_ms == self.clock_ms, "pinged now");
    }

    /// The physics ticks a tick grants at the interval of now: what the rate makes of it in the
    /// original's double arithmetic, `trunc(rate / (1000 / interval))` (lle:10055375), so 45 at
    /// 2250 ms and 20 a second; at the configuration's own interval, its own grant.
    fn granted(&self) -> u8 {
        if self.interval_ms == self.config.interval_ms {
            return self.config.grant;
        }
        let ticks_a_second = 1000.0f64 / f64::from(self.interval_ms);
        let covered = f64::from(self.config.rate) / ticks_a_second;
        assert!(covered >= 0.0, "a rate and an interval");
        #[allow(clippy::cast_possible_truncation, reason = "_ftol truncates toward zero")]
        let grant = (covered as u32).clamp(1, u32::from(GRANT_MAX));
        assert!(grant <= u32::from(GRANT_MAX), "not the mark of a tick before the game");
        u8::try_from(grant).expect("clamped")
    }

    /// The interval between ticks is `interval_ms` from now on (`+0x198`, and the event `+0xf8`
    /// that wakes the sender): the next tick is due that long from now, less [`EARLY_MS`].
    fn set_interval(&mut self, interval_ms: u32) {
        assert!(interval_ms > EARLY_MS, "a period");
        (self.interval_ms, self.since_sent_ms) = (interval_ms, EARLY_MS);
        assert!(self.since_sent_ms < self.interval_ms, "still to come");
    }

    /// Whether this period may send a tick (`TuneForSlowNetwork`, lle:100551b1, from its machine
    /// code). A tick someone has not acknowledged holds the next back: after two periods it is
    /// resent to them, then every third period, and after ten the round ends; the second
    /// round's end boots them (the first already, before the game). From the first period after
    /// the resend the interval is [`INTERVAL_MAX_MS`], so a silent client has about a minute in
    /// a game and twenty-four seconds before one. Once all answer, the interval follows the
    /// slowest's average answer ([`Server::follow_answers`]). What is left out is the tuning of
    /// the rate to the slowest machine (`TuneForSlowCPU`, `notes/network_messages.md` 4.3)
    /// **[port]**.
    fn tune(&mut self, heard: &mut Heard, out: &mut Outbox) -> bool {
        let lagging = self.sent.map_or(0, |s| s.missing() & self.slots());
        if self.lag.state == LAG_ROUND {
            self.lag.rounds += 1;
            self.lag.state = LAG_WATCH;
            if self.lag.rounds == LAG_ROUNDS_MAX {
                return false;
            }
        }
        let go = match self.lag.state {
            LAG_WATCH if lagging != 0 => {
                (self.lag.late, self.lag.events) = (self.lag.late + 1, self.lag.events + 1);
                if self.lag.late > 1 {
                    (self.lag.late, self.lag.state) = (0, LAG_RESEND);
                }
                false
            }
            LAG_WATCH => {
                self.lag.late = 0;
                self.follow_answers();
                true
            }
            LAG_RESEND | LAG_RESENDING if lagging == 0 => {
                (self.lag.tries, self.lag.state, self.lag.rounds) = (0, LAG_ROUND, 0);
                true
            }
            LAG_RESEND => {
                self.resend(lagging, out);
                (self.lag.tries, self.lag.state) = (self.lag.tries + 1, LAG_RESENDING);
                false
            }
            LAG_RESENDING => {
                if self.lag.tries % 3 == 0 {
                    self.lag.resent = true;
                    self.resend(lagging, out);
                }
                self.lag.laggers = lagging;
                self.lag.tries += 1;
                if self.lag.tries > LAG_TRIES_MAX {
                    (self.lag.tries, self.lag.state) = (0, LAG_BOOT);
                }
                if self.interval_ms + INTERVAL_UP_MS <= INTERVAL_MAX_MS && !self.host_gone {
                    self.lag.raises += 1;
                    self.set_interval(INTERVAL_MAX_MS);
                }
                false
            }
            booting => {
                self.lag.state = LAG_ROUND;
                let in_game = matches!(self.phase, Phase::Running | Phase::Paused);
                if self.lag.rounds < LAG_ROUNDS_MAX && in_game {
                    self.lag.resent = true;
                } else {
                    let gone = if booting == LAG_BOOT { lagging } else { self.slowest().1 };
                    self.boot(gone, heard);
                    self.set_interval(self.config.interval_ms);
                    self.lag.rounds = 0;
                }
                false
            }
        };
        assert!(self.lag.state <= LAG_SLOWEST, "a lag state");
        assert!(!go || lagging == 0, "a tick goes only when the last is acknowledged");
        go
    }

    /// The longest average answer of a client here, in milliseconds, and its slot's bit; 0 and
    /// none while nobody has an average (lle:1004f3ec).
    fn slowest(&self) -> (u32, u16) {
        let mut slowest = (0, 0);
        for slot in (1..=CLIENT_SLOTS).filter(|s| self.clients[usize::from(*s)].is_some()) {
            let average = self.lag.responses[usize::from(slot)].average_ms;
            if average > slowest.0 {
                slowest = (average, slot_bit(slot));
            }
        }
        assert!((slowest.0 == 0) == (slowest.1 == 0), "a time and whose");
        assert!(slowest.1.count_ones() <= 1, "one slot");
        slowest
    }

    /// The interval after a tick all acknowledged in time (lle:10055484 to 10055637): above the
    /// slowest average answer by a step, at most [`INTERVAL_MAX_MS`]; when it is already longer,
    /// a step up if ticks were late ten times, else a step down towards
    /// [`INTERVAL_LEAST_MS`], smaller steps the shorter it is. A game that cannot be slowed
    /// enough boots its slowest.
    fn follow_answers(&mut self) {
        let interval = self.interval_ms;
        let down = match interval {
            0..500 => 10,
            500..1000 => 20,
            _ => 100,
        };
        let answer = self.slowest().0;
        let events = core::mem::take(&mut self.lag.events);
        if answer > interval {
            if answer.saturating_add(INTERVAL_UP_MS) <= INTERVAL_MAX_MS {
                self.set_interval(answer + INTERVAL_UP_MS);
            } else if self.lag.raises < RAISES_MAX {
                self.lag.raises += 1;
                self.set_interval(INTERVAL_MAX_MS);
            } else {
                (self.lag.raises, self.lag.state) = (0, LAG_SLOWEST);
            }
        } else if events >= LATE_PERIODS_MAX {
            if interval + INTERVAL_UP_MS <= INTERVAL_MAX_MS {
                self.set_interval(interval + INTERVAL_UP_MS);
            } else {
                self.lag.state = LAG_SLOWEST;
            }
        } else if interval > INTERVAL_LEAST_MS + down {
            self.lag.raises = self.lag.raises.saturating_sub(1);
            self.set_interval(interval - down);
        }
        assert!(self.lag.events == 0, "counted anew");
        assert!(self.interval_ms > EARLY_MS, "a period");
    }

    /// The end of `TuneServer` (lle:100556b5): while a resent tick is still owed, and once more
    /// after it is not, who lags goes to everyone (`EEServer::ReportLaggers` 004c470e) with
    /// whether the tick was resent (`+0x207`). The report is a bit for each lagging world
    /// player, player 1's the lowest, in an 0xa8 sent at once to every slot
    /// (`SendMessageToAll(message, false)`, lle:1004feae) and handed to the host's own game.
    /// It goes only on the game form with more than one person playing, and an unchanged mask
    /// (`+0x332`) goes again only with the flag.
    fn report_laggers(&mut self, heard: &mut Heard, out: &mut Outbox) {
        let laggers = core::mem::take(&mut self.lag.laggers);
        let resent = core::mem::take(&mut self.lag.resent);
        let told = core::mem::replace(&mut self.lag.told, laggers != 0);
        if (laggers == 0 && !told) || !self.more_than_one || self.phase < Phase::MainScreen {
            return;
        }
        let mut mask = 0u16;
        for slot in (1..=CLIENT_SLOTS).filter(|s| laggers & slot_bit(*s) != 0) {
            if let Some(player) = self.player_of(slot) {
                mask |= 1 << (player - 1);
            }
        }
        if mask == self.lag.mask && !resent {
            return;
        }
        self.lag.mask = mask;
        out.push(To::Slots(self.slots()), &original_game::encode_lag_status(mask, resent));
        heard.lag = Some((mask, resent));
        assert!(laggers != 0 || mask == 0, "nobody lags");
        assert!(self.lag.laggers == 0, "the list starts again each period");
    }

    /// The last tick again, to the slots in `slots` (`FUN_1004fe4d`).
    fn resend(&self, slots: u16, out: &mut Outbox) {
        let Some(sent) = self.sent else { return };
        // A client that never acknowledged a tick may have missed the answer that seated it,
        // and takes no tick before it: that answer goes again first **[port: the original's
        // goes by guaranteed delivery]**.
        for slot in (1..=CLIENT_SLOTS).filter(|s| slots & slot_bit(*s) != 0) {
            if self.clients[usize::from(slot)].is_some_and(|c| !c.answering) {
                self.welcome(slot, out);
            }
        }
        out.push(To::Slots(slots & self.slots()), &sent.bytes[..crate::index(sent.length)]);
        assert!(sent.length <= TICK_BYTES_MAX, "a tick");
    }

    /// Packs the queued inputs (unless a pause is being sent) into the next tick, sends it to
    /// every slot, keeps it for acknowledgements, and hands it to the host to run.
    pub(crate) fn send_tick(
        &mut self,
        ticks: u8,
        checksum: bool,
        dump: bool,
        pack: bool,
        heard: &mut Heard,
        out: &mut Outbox,
    ) {
        let (taken, count) = if pack { self.take_inputs() } else { (0, 0) };
        let number = self.next_number;
        let message = Engine::Tick {
            number,
            ticks,
            unread: self.config.rate,
            checksum,
            dump,
            count,
            messages: &self.queue[..crate::index(taken)],
        };
        let route = Route { for_slot: EVERYONE, from_slot: FROM_HOST };
        let mut bytes = [0u8; DATAGRAM_BYTES_MAX as usize];
        let length = engine::encode(route, &message, &mut bytes).expect("a tick fits");
        self.note_packed(number, taken, heard);
        let mut tick = Tick {
            number,
            ticks,
            rate: self.config.rate,
            checksum: checksum && !dump,
            dump,
            count,
            inputs: [0; DATAGRAM_BYTES_MAX as usize],
            length: taken,
        };
        tick.inputs[..crate::index(taken)].copy_from_slice(&self.queue[..crate::index(taken)]);
        self.queue.copy_within(crate::index(taken)..crate::index(self.queued), 0);
        self.queued -= taken;
        let slots = self.slots();
        out.push(To::Slots(slots), &bytes[..crate::index(length)]);
        let sent_ms = self.clock_ms;
        let sent = Sent { bytes, length, number, sent_ms, sent_to: slots, acknowledged: 0 };
        self.sent = Some(sent);
        self.next_number += 1;
        if ticks != PRE_GAME {
            heard.tick = Some(tick);
        }
        self.after_acknowledgement();
        assert!(length <= TICK_BYTES_MAX, "within the original's bound");
        assert!(count > 0 || taken == 0, "inputs or none");
    }

    /// The queue cut to what the next tick holds beside one removal more: every removal in it,
    /// and of the rest, in order, what fits.
    fn trim_to_a_tick(&mut self) {
        let removal = |message: &[u8]| message[1] == original_game::ENGINE_REMOVE_PLAYER;
        let size = |queue: &[u8]| original_game::size(queue).expect("queued whole inputs");
        let (mut at, mut room) = (0, REMOVAL_BYTES);
        while at < self.queued {
            let rest = &self.queue[crate::index(at)..crate::index(self.queued)];
            room += if removal(rest) { REMOVAL_BYTES } else { 0 };
            at += size(rest);
        }
        let most = (TICK_BYTES_MAX - TICK_HEADER_BYTES - TICK_SLACK_BYTES).saturating_sub(room);
        let (mut at, mut kept, mut others, mut count, mut full) = (0, 0, 0, 0u32, false);
        while at < self.queued {
            let rest = &self.queue[crate::index(at)..crate::index(self.queued)];
            let (keep, length) = (removal(rest), size(rest));
            full |= !keep && (others + length > most || count == u32::from(u8::MAX / 2));
            if keep || !full {
                let from = crate::index(at)..crate::index(at + length);
                self.queue.copy_within(from, crate::index(kept));
                kept += length;
                (others, count) = if keep { (others, count) } else { (others + length, count + 1) };
            }
            at += length;
        }
        self.queued = kept;
        assert!(self.queued <= at, "nothing made up");
        assert!(others <= most, "room for the removals");
    }

    /// The whole inputs that fit the next tick, from the front of the queue: bytes and count.
    fn take_inputs(&self) -> (u32, u8) {
        let (mut taken, mut count) = (0u32, 0u8);
        while taken < self.queued && count < u8::MAX {
            let rest = &self.queue[crate::index(taken)..crate::index(self.queued)];
            let size = original_game::size(rest).expect("queued whole inputs");
            if TICK_HEADER_BYTES + taken + size + TICK_SLACK_BYTES > TICK_BYTES_MAX {
                break;
            }
            taken += size;
            count += 1;
        }
        assert!(taken <= self.queued, "within the queue");
        assert!(TICK_HEADER_BYTES + taken <= TICK_BYTES_MAX, "fits a tick");
        (taken, count)
    }

    /// What the packed inputs of tick `number` mean to the host: a join's 0x23 with result 0
    /// (complete once acknowledged) and the start of the game.
    fn note_packed(&mut self, number: u32, taken: u32, heard: &mut Heard) {
        let mut rest = &self.queue[..crate::index(taken)];
        for _ in 0..256 {
            let Ok((message, after)) = original_game::next(rest) else { break };
            rest = after;
            match message[1] {
                original_game::ENGINE_CONNECTION_RESPONSE => {
                    let slot = message[2];
                    let entry = self.clients.get_mut(usize::from(slot)).and_then(Option::as_mut);
                    if let Some(client) = entry.filter(|c| c.completing.is_some()) {
                        client.completing = Some(number);
                    }
                }
                original_game::ENGINE_START_GAME => {
                    self.start_number = Some(number);
                    heard.start = true;
                }
                original_game::ENGINE_REMOVE_PLAYER if message[4] == FROM_HOST => {
                    self.last_number = Some(number);
                }
                _ => {}
            }
        }
        assert!(rest.is_empty(), "whole inputs");
        assert!(number < self.next_number + 1, "the tick being sent");
    }

    /// Client `slot` acknowledged tick `number` (0x27).
    pub(crate) fn acknowledge(&mut self, slot: u8, number: u32, heard: &mut Heard) {
        if let Some(client) = self.clients[usize::from(slot)].as_mut()
            && client.completing.is_some_and(|tick| tick != u32::MAX && number >= tick)
        {
            client.completing = None;
            heard.complete = Some(slot);
        }
        if let Some(client) = self.clients[usize::from(slot)].as_mut() {
            client.answering = true;
        }
        let Some(sent) = self.sent.as_mut() else { return };
        // Every answer is timed from the last tick's first sending, a repeated one too.
        let time_ms = self.clock_ms.wrapping_sub(sent.sent_ms);
        self.lag.responses[usize::from(slot)].answered(time_ms);
        let owed = sent.missing();
        if sent.number == number {
            sent.acknowledged |= slot_bit(slot) & sent.sent_to;
        }
        let owing = sent.missing();
        let slots = self.slots();
        self.answered_all |= self.holding && owed & slots != 0 && owing & slots == 0;
        self.after_acknowledgement();
        assert!(slot >= 1, "a client's slot");
    }

    /// Client `slot` reported the checksum of tick `number`. Of a voted-out host's last tick the
    /// port's clients send only that, no 0x27 (`original_guest::removes_host`), and it says as
    /// well that they have the tick, so the host need not stay repeating it **[port]**.
    pub(crate) fn reported_last(&mut self, slot: u8, number: u32) {
        assert!(slot >= 1, "a client's slot");
        if self.last_number != Some(number) {
            return;
        }
        assert!(self.host_gone, "only a host on its way out has a last tick");
        if let Some(sent) = self.sent.as_mut() {
            sent.acknowledged |= slot_bit(slot) & sent.sent_to;
        }
    }

    /// The start's tick acknowledged by every slot: the game runs (`StartGame`, state 3).
    fn after_acknowledgement(&mut self) {
        let Some(sent) = self.sent else { return };
        if self.phase == Phase::Starting
            && self.start_number == Some(sent.number)
            && sent.missing() & self.slots() == 0
        {
            self.phase = Phase::Running;
            self.set_interval(self.config.interval_ms);
        }
        assert!(
            self.phase != Phase::Running
                || self.start_number.is_some()
                || self.reconnects.is_some()
        );
    }
}

/// The checksum vote.
impl Server<'_> {
    /// The host's own checksum of the world for tick `number`.
    pub fn checksummed(&mut self, number: u32, value: u32) -> Heard {
        let mut heard = Heard::default();
        self.log_checksum(number, value, FROM_HOST, &mut heard);
        assert!(heard.tick.is_none(), "a vote at most");
        heard
    }

    /// The host's number for the tick slot `slot` reports on as `number`. A 0x32 carries the
    /// client's own count of ticks, which a 0x38 does not set (lle:10052b68), while a migrated
    /// host counted on through the ticks it sent before that client was back. The original
    /// compares the two as they are, so after a migration it votes on different ticks and
    /// removes players who agree; the port's host adds what the count lacks, known from the
    /// 0x37, so a returning NeoEE or port player stays **[port]**. A number that would pass the
    /// last tick sent is left as it came.
    pub(crate) fn reported(&self, slot: u8, number: u32) -> u32 {
        let lacking = self.clients[usize::from(slot)].map_or(0, |c| c.lacking);
        let shifted = number.wrapping_add(lacking);
        let ours = if shifted < self.next_number { shifted } else { number };
        assert!(lacking == 0 || self.reconnects.is_some(), "only after a migration");
        assert!(ours == number || ours < self.next_number, "a tick sent");
        ours
    }

    /// A checksum report (`LogChecksumResponse`): kept by tick while more than one person
    /// plays; when everyone has reported, two values or more mark players out of sync: with
    /// two players everyone but the host, otherwise the reporters of every value but the
    /// most reported, ties going to the host's value (values compared in ascending order).
    pub(crate) fn log_checksum(&mut self, number: u32, value: u32, slot: u8, heard: &mut Heard) {
        if number == 0 || self.players < 2 {
            return;
        }
        let at = self.ballot(number);
        let ballot = self.ballots[at].as_mut().expect("found or made");
        let count = usize::from(ballot.count);
        if ballot.slots[..count].contains(&slot) || count >= ballot.slots.len() {
            return;
        }
        (ballot.values[count], ballot.slots[count]) = (value, slot);
        ballot.count += 1;
        if ballot.count < self.players {
            return;
        }
        let ballot = self.ballots[at].take().expect("complete");
        for entry in &mut self.ballots {
            if entry.is_some_and(|b| b.number <= number) {
                *entry = None;
            }
        }
        let marked = tally(&ballot, self.players);
        if marked != 0 {
            self.out_of_sync = Some(self.out_of_sync.unwrap_or(0) | marked);
            heard.vote = Some(Vote { number, out_of_sync: marked });
        } else {
            heard.agreed = Some(number);
        }
        assert!(self.ballots.iter().flatten().all(|b| b.number > number), "older ballots closed");
    }

    /// The ballot for tick `number`, made in a free entry or over the oldest.
    fn ballot(&mut self, number: u32) -> usize {
        if let Some(at) = self.ballots.iter().position(|b| b.is_some_and(|b| b.number == number)) {
            return at;
        }
        let free = self.ballots.iter().position(Option::is_none);
        let oldest = (0..BALLOTS).min_by_key(|at| self.ballots[*at].map_or(0, |b| b.number));
        let at = free.or(oldest).expect("sixteen entries");
        self.ballots[at] = Some(Ballot { number, values: [0; 16], slots: [0; 16], count: 0 });
        assert!(at < BALLOTS, "an entry");
        at
    }

    /// After the dump's tick, the marked players leave (`RemovePlayerFromGameInProgress(slot,
    /// true, true, false)`: booted and out of sync).
    fn remove_out_of_sync(&mut self, marked: u16, heard: &mut Heard) {
        for slot in (1..=CLIENT_SLOTS).chain([FROM_HOST]) {
            if marked & slot_bit(slot) != 0 {
                let removal = Removal { slot, out_of_sync: true, exiting: false, booted: true };
                self.remove(removal, heard);
            }
        }
        assert!(marked != 0, "someone was marked");
    }
}

/// The dump's tick to the clients it removes ([`Parting`]).
impl Server<'_> {
    /// Sends the slots in `marked`, about to be forgotten, the tick just sent by their peers, with
    /// the one `before` it that somebody still lacked, and keeps both to repeat.
    fn part(&mut self, marked: u16, before: Option<Sent>, out: &mut Outbox) {
        assert!(marked != 0, "someone was marked");
        let Some(sent) = self.sent else { return };
        let mut peers = [None; 16];
        for slot in (1..=CLIENT_SLOTS).filter(|s| marked & slot_bit(*s) != 0) {
            peers[usize::from(slot)] = self.peer(slot);
        }
        let ticks = [before, Some(sent)];
        let (number, left) = (sent.number, PARTING_REPEATS);
        self.parting = Some(Parting { peers, ticks, number, since_ms: 0, left });
        self.send_parting(out);
        assert!(before.is_none_or(|b| b.number < number), "the tick before");
    }

    fn send_parting(&self, out: &mut Outbox) {
        let Some(parting) = &self.parting else { return };
        for peer in parting.peers.iter().flatten() {
            for tick in parting.ticks.iter().flatten() {
                out.push(To::Peer(*peer), &tick.bytes[..crate::index(tick.length)]);
            }
        }
        assert!(parting.ticks[1].is_some(), "the dump's tick");
        assert!(out.count <= crate::original_server::OUTBOX_DATAGRAMS, "within the outbox");
    }

    /// The kept tick again each [`PARTING_PERIOD_MS`], to those that have not answered it.
    fn repeat_parting(&mut self, elapsed_ms: u32, out: &mut Outbox) {
        let Some(parting) = self.parting.as_mut() else { return };
        parting.since_ms = parting.since_ms.saturating_add(elapsed_ms);
        if parting.since_ms < PARTING_PERIOD_MS {
            return;
        }
        if parting.left == 0 || parting.peers.iter().all(Option::is_none) {
            self.parting = None;
            return;
        }
        (parting.since_ms, parting.left) = (0, parting.left - 1);
        assert!(parting.left < PARTING_REPEATS, "bounded");
        self.send_parting(out);
    }

    /// `peer`, in no slot, answers tick `number`: a removed client that has the dump's.
    pub(crate) fn parted(&mut self, peer: u32, number: u32) {
        let Some(parting) = self.parting.as_mut().filter(|p| number >= p.number) else { return };
        for entry in parting.peers.iter_mut().filter(|entry| **entry == Some(peer)) {
            *entry = None;
        }
        assert!(!parting.peers.contains(&Some(peer)), "told");
        assert!(number >= parting.number, "the dump's tick or later");
    }
}

/// The slots a complete ballot marks out of sync, by mask.
fn tally(ballot: &Ballot, players: u8) -> u16 {
    let count = usize::from(ballot.count);
    let (values, slots) = (&ballot.values[..count], &ballot.slots[..count]);
    let mut distinct = [0u32; 16];
    let mut kinds = 0usize;
    for value in values {
        if !distinct[..kinds].contains(value) {
            distinct[kinds] = *value;
            kinds += 1;
        }
    }
    if kinds <= 1 {
        return 0;
    }
    let mut marked = 0u16;
    if players == 2 {
        for slot in slots.iter().filter(|s| **s != FROM_HOST) {
            marked |= slot_bit(*slot);
        }
        return marked;
    }
    distinct[..kinds].sort_unstable();
    let host = slots.iter().position(|s| *s == FROM_HOST).map_or(0, |at| values[at]);
    let (mut best, mut best_count) = (0u32, 0usize);
    for value in &distinct[..kinds] {
        let reports = values.iter().filter(|v| *v == value).count();
        if reports > best_count || (reports == best_count && *value == host) {
            (best, best_count) = (*value, reports);
        }
    }
    for (value, slot) in values.iter().zip(slots) {
        if *value != best {
            marked |= slot_bit(*slot);
        }
    }
    assert!(best_count >= 1, "a winning value");
    marked
}

/// Pauses: a send-to-all-and-wait message, answered by everyone before it takes effect.
impl Server<'_> {
    /// The host pauses the running game (`PauseGame`).
    pub fn pause(&mut self) {
        if self.phase == Phase::Running && self.takes_pause() {
            self.pending = Some(PAUSE);
        }
        assert!(self.pending.is_none_or(|p| p == PAUSE || p == UNPAUSE), "a pause or not");
    }

    /// The host unpauses (`UnpauseGame`).
    pub fn unpause(&mut self) {
        if self.phase == Phase::Paused && self.takes_pause() {
            self.pending = Some(UNPAUSE);
        }
        assert!(self.pending.is_none_or(|p| p == PAUSE || p == UNPAUSE), "a pause or not");
    }

    /// Whether a pause or unpause can be queued: none is, and none is waited for. A save waited
    /// for does not stand in its way: it goes out once everyone has saved, as the original's
    /// queue has it (`SendToAllAndWait` lle:10054e7c). The save screen closes, which unpauses, as
    /// soon as the host's own copy is written, often before the others' answers.
    fn takes_pause(&self) -> bool {
        let saving = self.waiting.is_some_and(|w| w.kind == LOAD_OR_SAVE);
        assert!(!saving || self.sent_save.is_some(), "the save waited for");
        self.pending.is_none() && (saving || self.waiting.is_none())
    }

    /// Sends the pending pause or unpause to everyone with the tick's number as its id; with
    /// others in the game, ticks go every 3 s until everyone answers.
    fn start_wait(&mut self, out: &mut Outbox) {
        let kind = self.pending.take().expect("pending");
        let id = self.next_number;
        let mut bytes = [0u8; 12];
        bytes[1..4].copy_from_slice(&[kind, EVERYONE, FROM_HOST]);
        bytes[4..8].copy_from_slice(&id.to_le_bytes());
        bytes[8..12].copy_from_slice(&id.to_le_bytes());
        let sent_to = self.slots();
        out.push(To::Slots(sent_to), &bytes);
        let waiting = Waiting {
            kind,
            id,
            bytes,
            sent_to,
            answered: 0,
            waited_ms: 0,
            retries: 0,
            retry_ms: WAIT_RETRY_MS,
            retries_max: WAIT_RETRIES_MAX,
            interval_ms: self.interval_ms,
        };
        self.waiting = Some(waiting);
        self.holding = true;
        if self.more_than_one {
            self.set_interval(WAITING_INTERVAL_MS);
        }
        assert!(self.pending.is_none(), "sent");
    }

    /// A client's answer (0x34, 0x36) to the waiting message's id.
    pub(crate) fn answered(&mut self, slot: u8, kind: u8, datagram: &[u8], heard: &mut Heard) {
        let Some(waiting) = self.waiting.as_mut() else { return };
        let Some(id) = datagram.get(4..8) else { return };
        let id = u32::from_le_bytes([id[0], id[1], id[2], id[3]]);
        if kind == waiting.kind + 1 && id == waiting.id {
            waiting.answered |= slot_bit(slot);
        }
        self.finish_wait(heard);
        assert!(slot >= 1, "a client's slot");
    }

    /// Resends to whoever has not answered every 3 s, 40 times, then boots them.
    fn wait_elapse(&mut self, elapsed_ms: u32, heard: &mut Heard, out: &mut Outbox) {
        let slots = self.slots();
        let Some(waiting) = self.waiting.as_mut() else { return };
        waiting.waited_ms = waiting.waited_ms.saturating_add(elapsed_ms);
        let missing = waiting.sent_to & !waiting.answered & slots;
        if missing != 0 && waiting.waited_ms > waiting.retry_ms {
            waiting.waited_ms = 0;
            waiting.retries += 1;
            if waiting.retries < waiting.retries_max {
                match self.sent_save.as_ref().filter(|_| waiting.kind == LOAD_OR_SAVE) {
                    Some(save) => out.push(To::Slots(missing), save.message()),
                    None => out.push(To::Slots(missing), &waiting.bytes),
                }
            } else {
                self.boot(missing, heard);
            }
        }
        self.finish_wait(heard);
    }

    /// Everyone still here answered: the pause or the unpause takes effect (`Main`'s case 1
    /// or 10), and the interval returns.
    fn finish_wait(&mut self, heard: &mut Heard) {
        let Some(waiting) = self.waiting else { return };
        if waiting.sent_to & !waiting.answered & self.slots() != 0 {
            return;
        }
        if waiting.kind == PAUSE && self.phase == Phase::Running {
            self.phase = Phase::Paused;
            heard.paused = Some(true);
        } else if waiting.kind == UNPAUSE && self.phase == Phase::Paused {
            self.phase = Phase::Running;
            heard.paused = Some(false);
        }
        self.waiting = None;
        self.set_interval(waiting.interval_ms);
        self.answered_all |= core::mem::take(&mut self.holding);
        if waiting.kind == LOAD_OR_SAVE {
            self.sent_save = None;
        }
        assert!(self.waiting.is_none(), "done");
    }
}

/// The network save's wait (`notes/neoee_host.md` 12): the host's request goes to everyone
/// on
/// its own before the next tick, which grants nothing, and no physics tick is granted until
/// every client answers.
impl Server<'_> {
    /// The host asks every peer to save (`EEMLoadOrSaveGame`, `message` as
    /// `crate::original_save::write` makes it, from the host's slot): held for the next tick,
    /// before which it goes out and the wait for `wait_id` starts. Refused while another save
    /// is pending or waited for, for a message that is not a request with that id, or before
    /// the game runs. A paused game saves too, as the save screen's own pause makes it: the
    /// original sends what waits in its queue in either state (`SendCommunicationsTick`
    /// lle:10054ab8). Whether it was taken.
    pub fn save(&mut self, message: &[u8], wait_id: u32) -> bool {
        let request = crate::original_save::read(message);
        let busy = self.pending_save.is_some() || self.sent_save.is_some();
        let in_game = matches!(self.phase, Phase::Running | Phase::Paused);
        if !in_game || busy || request.map(|r| r.wait_id) != Ok(wait_id) {
            return false;
        }
        let mut save = SaveRequest {
            bytes: [0; crate::original_save::REQUEST_BYTES_MAX as usize],
            length: u32::try_from(message.len()).expect("a read request is bounded"),
            wait_id,
        };
        save.bytes[..message.len()].copy_from_slice(message);
        self.pending_save = Some(save);
        assert!(save.length <= crate::original_save::REQUEST_BYTES_MAX, "a bounded request");
        assert!(self.sent_save.is_none(), "one save at a time");
        true
    }

    /// The save request goes out on its own, stamped with the number of the tick it precedes,
    /// to every slot and to the host's own game (`heard.save_request`); everyone in a slot is
    /// waited for.
    fn start_save_wait(&mut self, heard: &mut Heard, out: &mut Outbox) {
        let mut save = self.pending_save.take().expect("a save pending");
        let held = save;
        let stamped =
            crate::original_save::stamped(held.message(), self.next_number, &mut save.bytes);
        save.length = stamped.expect("a request read once reads again");
        out.push(To::Slots(self.slots()), save.message());
        (self.sent_save, heard.save_request) = (Some(save), Some(save));
        let id = save.wait_id;
        let waiting = Waiting {
            kind: LOAD_OR_SAVE,
            id,
            bytes: [0; 12],
            sent_to: self.slots(),
            answered: 0,
            waited_ms: 0,
            retries: 0,
            retry_ms: SAVE_RETRY_MS,
            retries_max: SAVE_RETRIES_MAX,
            interval_ms: self.interval_ms,
        };
        self.waiting = Some(waiting);
        self.holding = true;
        if self.more_than_one {
            self.set_interval(WAITING_INTERVAL_MS);
        }
        assert!(self.pending_save.is_none(), "started");
        assert!(self.sent_save.is_some(), "kept for the resends");
    }

    /// A client's 0x9a: its copy is saved (`NESynchronousServer::LogResponse` lle:1005448d marks
    /// the slot answered for the waited message).
    pub(crate) fn save_answered(&mut self, slot: u8, message: &[u8], heard: &mut Heard) {
        let Some(id) = crate::original_save::read_answer(message) else { return };
        let Some(waiting) = self.waiting.as_mut() else { return };
        if waiting.kind == LOAD_OR_SAVE && id == waiting.id {
            waiting.answered |= slot_bit(slot);
        }
        self.finish_wait(heard);
        assert!(slot >= 1, "a client's slot");
    }
}

/// Leaving and removals.
impl Server<'_> {
    /// A client leaves (0x24): it is removed for everyone (`EEServer::RemovePlayer(slot, false,
    /// exiting)`, queued as `EEARemovePlayer` by `EEServer::ProcessSystemMessage_004c3839`).
    /// Nothing answers it: no code of the game or the engine builds a 0x25 to send (its sending
    /// constructor, lle:10008b34, has no caller, the game imports none of its methods, and its
    /// vtable is written only there and by the message factory reading one, lle:1004d1d7)
    /// **[sure]**.
    pub(crate) fn left(&mut self, slot: u8, exiting: bool, heard: &mut Heard) {
        let removal = Removal { slot, out_of_sync: false, exiting, booted: false };
        self.remove(removal, heard);
        assert!(self.clients[usize::from(slot)].is_none(), "gone");
    }

    /// The host leaves its game (`EEExitGame` 00663432 on a server in state 0, 3 or 4: the
    /// removal action 008297c0 for slot 0xfe, exiting): before the game every client is told
    /// the host is gone; in one, the next tick carries the 0x2b of 0xfe, on which each client
    /// takes the host as lost at once (`EEClient::OnPlayerDropped` 004b02fc calls
    /// `HandleConnectionLost`) rather than after its silence. A pause or save still waited for
    /// is given up, as it would hold the tick's inputs back. The caller goes on calling
    /// [`Server::elapse`] until [`Server::told_gone`]. The host stays only a moment for that, so
    /// the word goes in the very next tick, at the game's own interval **[port]**: orders still
    /// queued beyond what that tick holds, which after a long wait for somebody can be many
    /// ticks' worth, are dropped, as nobody has run them.
    pub fn host_leaves(&mut self, heard: &mut Heard) {
        if let Some(waiting) = self.waiting.take() {
            self.interval_ms = waiting.interval_ms;
        }
        (self.pending, self.pending_save, self.sent_save) = (None, None, None);
        if self.phase <= Phase::MainScreen {
            self.dissolve(heard);
            self.host_gone = true;
        } else if !self.host_gone {
            self.trim_to_a_tick();
            let removal =
                Removal { slot: FROM_HOST, out_of_sync: false, exiting: true, booted: false };
            self.remove(removal, heard);
        }
        self.interval_ms = self.config.interval_ms;
        self.since_sent_ms = self.interval_ms;
        assert!(self.host_gone, "out of its game");
        assert!(self.waiting.is_none(), "nothing holds the last tick back");
    }

    /// The leaving host's last tick again, to everyone who has not acknowledged it: a client
    /// without it would run other orders than the rest, or hear of the host's going only by
    /// its silence, after the new host stopped waiting **[port]**.
    pub fn repeat_farewell(&self, out: &mut Outbox) {
        assert!(self.host_gone, "a host on its way out");
        let owed = self.sent.map_or(0, |s| s.missing()) & self.slots();
        if owed != 0 {
            self.resend(owed, out);
        }
        assert!(owed == 0 || out.count > 0, "sent again");
    }

    /// Whether everyone still here has the word that the host is gone.
    pub fn told_gone(&self) -> bool {
        let owed = self.sent.map_or(0, |s| s.missing()) & self.slots();
        let told = self.slots() == 0 || (self.last_number.is_some() && owed == 0);
        assert!(self.last_number.is_none() || self.host_gone, "told only once gone");
        told && self.farewells.iter().all(Option::is_none)
    }

    /// Boots every slot in `slots` (`BootAllLaggers`: `RemovePlayer(slot, true, false)`).
    fn boot(&mut self, slots: u16, heard: &mut Heard) {
        for slot in 1..=CLIENT_SLOTS {
            if slots & slot_bit(slot) != 0 && self.clients[usize::from(slot)].is_some() {
                let removal = Removal { slot, out_of_sync: false, exiting: false, booted: true };
                self.remove(removal, heard);
            }
        }
        assert_eq!(self.slots() & slots, 0, "every one gone");
    }

    /// Removes a player: in a game, a 0x2b for everyone whose first byte is the removed
    /// client's world player, or 0xfe for the host, and the slot leaves the game. Before the
    /// game it only leaves. `RemovePlayerFromGameInProgress` (lle:1005499e) walks the world
    /// players from 1 and writes the one whose slot is the removed slot: its `GetSendToSlot`
    /// is `EEServer`'s vtable slot 0x58, 004c379b, which reads the player table's `+0x464`
    /// (the player's network slot) for a valid player (slot 0x64, 004c3e96), so the key is a
    /// world player, as `OnPlayerDropped` (004c34ad, 004b02fc) reads it. A client not loaded
    /// as a player yet is named by none, and nothing is sent: the walk's one send is on a
    /// valid player whose slot matches, and it ends without one (1005499e) **[sure]**.
    pub(crate) fn remove(&mut self, removal: Removal, heard: &mut Heard) {
        let named = if removal.slot == FROM_HOST {
            self.before_game_host_removal(removal);
            self.host_gone = true;
            Some(FROM_HOST)
        } else {
            let client = self.clients[usize::from(removal.slot)].take();
            if let Some(client) = client {
                self.before_game_removal(removal, &client);
            }
            client.map(|c| c.player)
        };
        let Some(named) = named else { return };
        if self.phase >= Phase::Starting && named != 0 {
            let message = Engine::RemovePlayer {
                slot: named,
                out_of_sync: removal.out_of_sync,
                exiting: removal.exiting,
                booted: removal.booted,
            };
            self.enqueue_engine(Route { for_slot: EVERYONE, from_slot: FROM_HOST }, &message);
            self.players = self.players.saturating_sub(1).max(1);
        }
        heard.removed = Some(removal);
        // A client gone while the host waits for everyone's 0x5e or 0x98 no longer holds the
        // start back: `EEServer::RemovePlayer_004c2ff7`, in the loading states, hands the host a
        // 0x5e (waiting to load, `+0x336 == 1`) or a 0x98 (waiting for the game screen, 2) in
        // the leaver's name and counts it, so the others go on.
        if self.phase == Phase::Loading {
            self.after_load(heard);
        } else if self.phase == Phase::MainScreen {
            self.after_screen(heard);
        }
        assert!(removal.slot == FROM_HOST || self.clients[usize::from(removal.slot)].is_none());
    }
}

/// A migrated host (`notes/network_messages.md` 7.2 and 7.3).
impl<'a> Server<'a> {
    /// The peer elected host: a server whose ticks continue its game counter `tick`, playing
    /// world player `own_player`, waiting for `expected` others from the election's `seats`
    /// (`EEServer` "Migrated Server", 004c2536). Before the resume its ticks are pre-game
    /// ticks, as the server is not yet running.
    pub fn migrated(
        config: Config<'a>,
        seats: [Seat; WORLD_PLAYERS as usize],
        own_player: u8,
        tick: u32,
        expected: u8,
    ) -> Server<'a> {
        let mut server = Server::new(Config { first_number: tick.max(1), ..config });
        server.phase = Phase::Reconnecting;
        (server.seats, server.own_player, server.more_than_one) = (seats, own_player, true);
        server.reconnects = Some(Reconnects::start(expected, tick, 0));
        let mut heard = Heard::default();
        if expected == 0 {
            server.resume(&mut heard);
        }
        assert!(own_player >= 1, "a world player");
        assert!(server.phase == Phase::Reconnecting || expected == 0, "waiting for others");
        server
    }

    /// A reconnection request (0x37) from a new peer: taken while others are missing; the
    /// peer gets the next free slot, world player `player` its seat, and a 0x38 with the
    /// slot and the next tick.
    pub(crate) fn reconnection(
        &mut self,
        peer: u32,
        tick: u32,
        player: u32,
        address: &[u8],
        heard: &mut Heard,
        out: &mut Outbox,
    ) {
        let Some(reconnects) = self.reconnects.as_mut() else { return };
        let free = (1..=CLIENT_SLOTS).find(|s| self.clients[usize::from(*s)].is_none());
        let seat = u8::try_from(player).ok().filter(|p| (1..WORLD_PLAYERS).contains(p));
        let (Some(slot), Some(seat), Phase::Reconnecting) = (free, seat, self.phase) else {
            return;
        };
        let now = u64::from(self.clock_ms);
        if reconnects.request(slot, tick, player, now).is_none() {
            return;
        }
        let mut client = Client {
            peer,
            block: seat - 1,
            name: [0; NAME_BYTES_MAX as usize],
            name_length: 0,
            version: [0; crate::original_engine::TEXT_BYTES_MAX as usize],
            version_length: 0,
            address: [0; NAME_BYTES_MAX as usize],
            address_length: 0,
            firewalled: false,
            player: seat,
            on_screen: true,
            completing: None,
            answering: false,
            lacking: 0,
        };
        client.address_length = copy_text(&mut client.address, address);
        self.clients[usize::from(slot)] = Some(client);
        self.lag.responses[usize::from(slot)] = Responses::default();
        self.seats[usize::from(seat)].slot = slot;
        let lacking = self.first_tick_of(slot).wrapping_sub(tick);
        if let Some(client) = self.clients[usize::from(slot)].as_mut() {
            client.lacking = lacking;
        }
        self.welcome(slot, out);
        heard.joined = Some((peer, slot, seat - 1));
        assert!(self.slot_of(peer) == Some(slot), "seated");
    }

    /// The resume (`RestartGame`): a slot info (0x7c) for every human seat and the restart
    /// (0x91) for everyone, and the game runs with those back.
    pub(crate) fn resume(&mut self, heard: &mut Heard) {
        let players = self.reconnects.map_or(1, |r| r.players());
        let seats = self.seats;
        let mut messages = [[0u8; migration::SLOT_INFO_BYTES as usize]; 17];
        let mut count = 0usize;
        let mut restarting = [0u8; migration::RESTARTING_BYTES as usize];
        migration::resume(&seats, &mut |bytes| {
            if bytes.len() == migration::SLOT_INFO_BYTES as usize && count < 16 {
                messages[count].copy_from_slice(bytes);
                count += 1;
            } else if bytes.len() == restarting.len() {
                restarting.copy_from_slice(bytes);
            }
        });
        for message in &messages[..count] {
            self.enqueue(message);
        }
        self.enqueue(&restarting);
        (self.players, self.more_than_one) = (players, players != 1);
        self.phase = Phase::Running;
        self.set_interval(self.config.interval_ms);
        heard.resumed = true;
        assert_eq!(restarting[1], migration::GAME_RESTARTING, "the restart went");
        assert!(count <= usize::from(BLOCKS), "a seat each");
    }
}
