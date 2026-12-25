//! Host migration and the lobby's ping, as the original does them (`notes/network_messages.md`
//! 7): when a game's host drops, every peer elects the same new host from the player table, the
//! new host waits for the others to reconnect, and it resumes the game by telling everyone
//! each player's slot.
//!
//! **Losing the host** (`EEClient::HandleConnectionLost` 004b0b74): in a game, with migration
//! allowed (`+0xf6`), the client logs string 0x779d, waits [`LOST_PAUSE_MS`] and queues an
//! `EEAServerMigration`.
//!
//! **The election** (`EEAServerMigration::Execute` 0040529a), once the owed physics ticks have
//! run, only when the connection is not already marked lost (`+0xe0`): [`elect`]. Every peer
//! walks the same table in the same order, so they agree without a message. The new host makes
//! a server ("Migrated Server") whose communications tick continues the client's game counter,
//! and waits for the others ([`Reconnects`]); the others wait [`CLIENT_WAIT_MS`], connect to
//! the new host's address and send a reconnection request (0x37: the game counter, the world
//! player index).
//!
//! **The new host** (`NESynchronousServer::ProcessPendingPlayerInputs2` lle:100546ab, `Main`
//! lle:1005581d, `EEServer::ProcessSystemMessage` 004c3839, `RestartGame` 004c45bd):
//! [`Reconnects`]. When it resumes, it sends a migration slot info (0x7c) for every human
//! player, then a game-restarting message (0x91); each peer applies the slot info
//! ([`apply_slot_info`], `EEMMigrationSlotInfo::Execute` 004b9a20), so a player who did not
//! come back is marked out on every peer at the same communications tick.
//!
//! **The ping** (`NESynchronousServer::SendCommunicationsTick` lle:10054ab8 and
//! `EEServer::ProcessSystemMessage`): before the game runs, while pinging is on, the host sends
//! a connection check (0x29) with its clock when more than [`PING_PERIOD_MS`] have passed since
//! the last; a client echoes it (0x2a); the host halves the round trip, grades it
//! ([`ping_quality`]) and tells everyone (0x7a, [`PingStat`]), whose lobby block keeps it at
//! `+0x1c` (`EEMUpdatePingStat::Execute` 004bfa9b).

use super::original_messages::{Fields, encode};

/// A slot byte: the host's, and none (gone, or a computer).
pub const HOST_SLOT: u8 = 0xfe;
pub const NO_SLOT: u8 = 0xff;
/// The messages this module writes, and their sizes.
pub const UPDATE_PING_STAT: u8 = 0x7a;
pub const PING_STAT_BYTES: u32 = 10;
pub const MIGRATION_SLOT_INFO: u8 = 0x7c;
pub const SLOT_INFO_BYTES: u32 = 7;
pub const GAME_RESTARTING: u8 = 0x91;
pub const RESTARTING_BYTES: u32 = 5;

/// A client's pause between losing the host and starting the election (`Sleep(500)` in
/// `HandleConnectionLost`).
pub const LOST_PAUSE_MS: u32 = 500;
/// A client's wait before connecting to the new host (`Sleep(7000)` in the election).
pub const CLIENT_WAIT_MS: u32 = 7_000;
/// How long the new host waits for reconnections (`Main`'s event 6), and how often it looks.
pub const RECONNECT_WINDOW_MS: u64 = 20_000;
pub const RECONNECT_POLL_MS: u64 = 1_000;
/// Once everyone is back, a wait longer than [`ALL_BACK_LONGEST_MS`] is cut to
/// [`ALL_BACK_WAIT_MS`] (`Main`'s event 9: `0xdac < deadline − now`, then `now + 3000`).
pub const ALL_BACK_LONGEST_MS: u64 = 3_500;
pub const ALL_BACK_WAIT_MS: u64 = 3_000;
/// The connection check's period before the game: sent when strictly more has passed.
pub const PING_PERIOD_MS: u32 = 3_000;

const _: () = assert!(PING_PERIOD_MS > 0);
const _: () = assert!(ALL_BACK_WAIT_MS < ALL_BACK_LONGEST_MS);

/// The language strings these steps log (`UResourceFile::GetString`).
pub const STRING_HOST_LOST: u32 = 0x779d;
pub const STRING_MIGRATING: u32 = 0x7790;
pub const STRING_NOW_HOSTING: u32 = 0x7792;
pub const STRING_NEW_HOST: u32 = 0x7793;
pub const STRING_PLAYER_LEFT: u32 = 0x7794;
pub const STRING_RESUMED: u32 = 0x77aa;

/// One world player as the election reads it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Seat {
    /// A person plays it (`+0x9b8`, the human player object, non-null).
    pub human: bool,
    /// Its network slot (`+0x464`): [`HOST_SLOT`], [`NO_SLOT`], or a client's.
    pub slot: u8,
    /// Behind a firewall, so it cannot host (`+0xb43`; from the room's 0x6a flag, likely).
    pub firewalled: bool,
    /// Out of the game (`+0x467`).
    pub out: bool,
}

/// What a peer does after the election.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// This peer hosts and waits for `reconnects` others ([`Reconnects::start`]).
    Host { reconnects: u8 },
    /// This peer connects to world player `player`'s address after [`CLIENT_WAIT_MS`].
    Join { player: u8 },
}

/// The election (`EEAServerMigration::Execute`): `seats` is the world's players, world player 0
/// (nature) first, updated in place; `local` the local player's index. Returns `None` when no
/// seat could be chosen (the local seat is not a person's, which the original never meets).
///
/// The walk from player 1 up: the old host's slot becomes none and it is not counted; a seat
/// already without a slot is skipped; every other person counts as present. The first present
/// person who is not behind a firewall (or anyone, when every candidate is) becomes the host;
/// the other present people lose their slots until they reconnect, except the local player,
/// who keeps its own.
pub fn elect(seats: &mut [Seat], local: u8) -> Option<Outcome> {
    let count = seats.len();
    let local_index = usize::from(local);
    if local_index == 0 || local_index >= count || !seats[local_index].human {
        return None;
    }
    // Whether anyone could host without a firewall: a person with a client's slot.
    let open = seats
        .iter()
        .skip(1)
        .any(|s| s.human && !s.firewalled && s.slot != HOST_SLOT && s.slot != NO_SLOT);
    let mut chosen: Option<Outcome> = None;
    let mut present = 0u8;
    for (index, seat) in seats.iter_mut().enumerate().skip(1) {
        if !seat.human {
            continue;
        }
        let eligible = chosen.is_none() && (!seat.firewalled || !open);
        if seat.slot == HOST_SLOT {
            seat.slot = NO_SLOT;
            continue;
        }
        if index == local_index {
            if eligible {
                chosen = Some(Outcome::Host { reconnects: 0 });
                seat.slot = HOST_SLOT;
            }
        } else if seat.slot == NO_SLOT {
            continue;
        } else if eligible {
            let player = u8::try_from(index).expect("a world player index");
            chosen = Some(Outcome::Join { player });
            seat.slot = HOST_SLOT;
        } else {
            seat.slot = NO_SLOT;
        }
        present = present.wrapping_add(1);
    }
    let outcome = match chosen? {
        Outcome::Host { .. } => Outcome::Host { reconnects: present - 1 },
        join => join,
    };
    assert_eq!(seats.iter().filter(|s| s.slot == HOST_SLOT).count(), 1, "one host");
    assert!(present >= 1, "the chosen host is present");
    Some(outcome)
}

/// What a migration slot info does on a peer ([`apply_slot_info`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SlotInfoEffects {
    /// Log [`STRING_PLAYER_LEFT`] with the player's name (the player had a client's slot).
    pub left: bool,
    /// The player is marked out with result 2, lost (`MarkPlayerOut`, `SetGameResult(2)`).
    pub out: bool,
    /// Log [`STRING_RESUMED`]: the slot info names the local player and this peer hosts.
    pub resumed: bool,
}

/// A migration slot info (0x7c, `EEMMigrationSlotInfo::Execute`) naming `player` with `slot`,
/// applied to `seats` on a peer whose own player is `local`; `hosting` is whether that peer is
/// the host (the communications object's slot 3). A player index past the table is refused.
pub fn apply_slot_info(
    seats: &mut [Seat],
    player: u8,
    slot: u8,
    local: u8,
    hosting: bool,
) -> Option<SlotInfoEffects> {
    let seat = seats.get_mut(usize::from(player))?;
    let mut effects = SlotInfoEffects { left: false, out: false, resumed: false };
    if slot == NO_SLOT {
        effects.left = seat.slot != NO_SLOT && seat.slot != HOST_SLOT;
        if !seat.out {
            seat.out = true;
            effects.out = true;
        }
    }
    seat.slot = slot;
    effects.resumed = player == local && hosting;
    assert_eq!(seat.slot, slot, "the slot told");
    assert!(!effects.out || slot == NO_SLOT, "only a missing player is marked out");
    Some(effects)
}

/// The migration slot info for world player `player` with `slot`, from the host to everyone.
pub fn slot_info(player: u8, slot: u8) -> [u8; SLOT_INFO_BYTES as usize] {
    let values = [u32::from(player), u32::from(slot)];
    let fields = Fields::new(MIGRATION_SLOT_INFO, HOST_SLOT, &values).expect("two fields");
    let mut out = [0u8; SLOT_INFO_BYTES as usize];
    let size = encode(&fields, &mut out).expect("the layout's seven bytes");
    assert_eq!(size, SLOT_INFO_BYTES, "the size table's");
    assert_eq!(out[1], MIGRATION_SLOT_INFO, "the type");
    out
}

/// The game-restarting message (0x91, no fields), from the host to everyone.
pub fn game_restarting() -> [u8; RESTARTING_BYTES as usize] {
    let fields = Fields::new(GAME_RESTARTING, HOST_SLOT, &[]).expect("no fields");
    let mut out = [0u8; RESTARTING_BYTES as usize];
    let size = encode(&fields, &mut out).expect("the header and the game byte");
    assert_eq!(size, RESTARTING_BYTES, "the size table's");
    assert_eq!(out[1], GAME_RESTARTING, "the type");
    out
}

/// Where the new host's wait stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    Waiting,
    Resumed,
}

/// The new host's wait for the other players (`NESynchronousServer` `+0x1c0` expected,
/// `+0x1f0` back, `+0x1f4` the lowest game counter heard).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Reconnects {
    expected: u8,
    back: u8,
    deadline_ms: u64,
    lowest: u32,
    phase: Phase,
}

/// A reconnection the new host accepts: answer `slot` with a reconnection response (0x38:
/// result 0, the slot, the host's communications tick) and set world player `player`'s slot to
/// `slot` (`EEServer::ProcessSystemMessage`'s 0x37 case).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Welcome {
    pub slot: u8,
    pub player: u32,
}

impl Reconnects {
    /// The wait for `expected` players, from `now_ms` with the host's communications tick
    /// `tick`. With nobody to wait for, the game resumes at once (the election calls the
    /// server's resume directly when only the new host is present).
    pub fn start(expected: u8, tick: u32, now_ms: u64) -> Reconnects {
        let phase = if expected == 0 { Phase::Resumed } else { Phase::Waiting };
        let wait = Reconnects {
            expected,
            back: 0,
            deadline_ms: now_ms + RECONNECT_WINDOW_MS,
            lowest: tick,
            phase,
        };
        assert!(wait.deadline_ms > now_ms, "a window ahead");
        assert_eq!(wait.back, 0, "nobody back yet");
        wait
    }

    /// Whether the game has resumed.
    pub fn resumed(&self) -> bool {
        assert!(self.back <= self.expected, "never more back than expected");
        self.phase == Phase::Resumed
    }

    /// The lowest game counter a returning player sent, or the host's own tick.
    pub fn lowest(&self) -> u32 {
        assert!(self.back <= self.expected, "never more back than expected");
        self.lowest
    }

    /// A reconnection request (0x37) from `slot` with its game counter `tick` and world player
    /// `player`, at `now_ms`. Accepted while players are missing and the game has not resumed;
    /// when the last expected one is back, the wait is cut short.
    pub fn request(&mut self, slot: u8, tick: u32, player: u32, now_ms: u64) -> Option<Welcome> {
        if self.phase != Phase::Waiting || self.back >= self.expected {
            return None;
        }
        self.lowest = self.lowest.min(tick);
        self.back += 1;
        if self.back == self.expected
            && self.deadline_ms > now_ms
            && self.deadline_ms - now_ms > ALL_BACK_LONGEST_MS
        {
            self.deadline_ms = now_ms + ALL_BACK_WAIT_MS;
        }
        assert!(self.back <= self.expected, "never more back than expected");
        assert!(self.lowest <= tick, "the lowest counter heard");
        Some(Welcome { slot, player })
    }

    /// Looks at the clock (every [`RECONNECT_POLL_MS`], and on each message): past the
    /// deadline the game resumes, whoever is back. Returns true once, when it resumes.
    pub fn poll(&mut self, now_ms: u64) -> bool {
        if self.phase != Phase::Waiting || now_ms <= self.deadline_ms {
            return false;
        }
        self.phase = Phase::Resumed;
        assert!(self.resumed(), "resumed");
        assert!(now_ms > self.deadline_ms, "after the deadline");
        true
    }

    /// The players in the game once resumed (`+0x2c`): the host and those back.
    pub fn players(&self) -> u8 {
        assert!(self.back <= self.expected, "never more back than expected");
        assert!(self.back < u8::MAX, "a byte with room for the host");
        self.back + 1
    }
}

/// The resume (`EEServer::RestartGame` 004c45bd): a slot info for every human player from 1
/// up, in order, through `send`; then the game-restarting message. The caller also lowers the
/// message manager's lowest tick to the host's tick less one, sets "more than one player" when
/// [`Reconnects::players`] is not 1, and logs [`STRING_RESUMED`].
pub fn resume(seats: &[Seat], send: &mut dyn FnMut(&[u8])) -> u32 {
    let mut sent = 0u32;
    for (index, seat) in seats.iter().enumerate().skip(1) {
        if !seat.human {
            continue;
        }
        let player = u8::try_from(index).expect("a world player index");
        send(&slot_info(player, seat.slot));
        sent += 1;
    }
    send(&game_restarting());
    assert!(crate::index(sent) < seats.len().max(1), "one a human seat at most");
    assert!(sent <= 0xff, "a bounded table");
    sent + 1
}

/// The grade of a connection's half round trip in milliseconds, as an `f32`'s bits (the ping
/// statistic, `EEServer::ProcessSystemMessage`'s 0x2a case): 1.0 under 51 ms, 0.8 under 151,
/// 0.6 under 251, 0.4 under 501, 0.2 under 751, else 0. The constants are `.rdata`'s
/// (`DAT_008254fc`, `DAT_008257cc`, `DAT_00825998`, `DAT_008254ec`).
pub fn ping_quality(half_round_trip_ms: u32) -> u32 {
    const GRADES: [(u32, u32); 5] = [
        (0x33, 0x3f80_0000),
        (0x97, 0x3f4c_cccd),
        (0xfb, 0x3f19_999a),
        (0x1f5, 0x3ecc_cccd),
        (0x2ef, 0x3e4c_cccd),
    ];
    let grade = GRADES.iter().find(|(below, _)| half_round_trip_ms < *below).map_or(0, |g| g.1);
    assert!(grade == 0 || f32::from_bits(grade) > 0.0, "a positive grade or none");
    assert!(f32::from_bits(grade) <= 1.0, "at most one");
    grade
}

/// Half the round trip of a connection check echoed at `now_ms` that the host sent at
/// `sent_ms`, its clock's milliseconds: unsigned, so a clock that wrapped still subtracts.
pub fn half_round_trip(sent_ms: u32, now_ms: u32) -> u32 {
    let half = now_ms.wrapping_sub(sent_ms) >> 1;
    assert!(half <= u32::MAX >> 1, "a halved difference");
    assert!(half.wrapping_mul(2) <= now_ms.wrapping_sub(sent_ms), "rounded down");
    half
}

/// A ping statistic (0x7a): the lobby block `block` (`+0x14`) and its grade (`+0x10`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PingStat {
    pub block: u8,
    pub quality: u32,
}

impl PingStat {
    /// The message, from the host to everyone (`EEMUpdatePingStat` 004c52ca, sent only for a
    /// human block by `EEServer::SendPingStat` 004c4c7c).
    pub fn encode(&self) -> [u8; PING_STAT_BYTES as usize] {
        let values = [u32::from(self.block), self.quality];
        let fields = Fields::new(UPDATE_PING_STAT, HOST_SLOT, &values).expect("two fields");
        let mut out = [0u8; PING_STAT_BYTES as usize];
        let size = encode(&fields, &mut out).expect("the layout's ten bytes");
        assert_eq!(size, PING_STAT_BYTES, "the size table's");
        assert_eq!(out[5], self.block, "the block first");
        out
    }
}

/// Whether the host's connection check is due before the game (strictly more than
/// [`PING_PERIOD_MS`] since the last, on the host's clock).
pub fn ping_due(last_ms: u32, now_ms: u32) -> bool {
    let due = now_ms.wrapping_sub(last_ms) > PING_PERIOD_MS;
    assert!(!due || now_ms != last_ms, "time passed");
    assert!(!due || now_ms.wrapping_sub(last_ms) > 0, "a positive interval");
    due
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn person(slot: u8) -> Seat {
        Seat { human: true, slot, firewalled: false, out: false }
    }
    const NATURE: Seat = Seat { human: false, slot: NO_SLOT, firewalled: false, out: false };
    const COMPUTER: Seat = NATURE;

    /// Host in seat 1 drops; seats 2 (local), 3 and 5 are people, 4 a computer. Every peer
    /// picks seat 2, the first person after the old host: on seat 2 it hosts and waits for
    /// two, on seat 3 it joins seat 2, and the others' slots are cleared until they return.
    #[test]
    fn every_peer_elects_the_first_person_after_the_old_host() {
        let table = [NATURE, person(HOST_SLOT), person(1), person(2), COMPUTER, person(3)];
        let mut on_two = table;
        assert_eq!(elect(&mut on_two, 2), Some(Outcome::Host { reconnects: 2 }));
        let slots: [u8; 6] = core::array::from_fn(|i| on_two[i].slot);
        assert_eq!(slots, [NO_SLOT, NO_SLOT, HOST_SLOT, NO_SLOT, NO_SLOT, NO_SLOT]);
        let mut on_three = table;
        assert_eq!(elect(&mut on_three, 3), Some(Outcome::Join { player: 2 }));
        let slots: [u8; 6] = core::array::from_fn(|i| on_three[i].slot);
        assert_eq!(slots, [NO_SLOT, NO_SLOT, HOST_SLOT, 2, NO_SLOT, NO_SLOT], "keeps its own");
        let mut on_five = table;
        assert_eq!(elect(&mut on_five, 5), Some(Outcome::Join { player: 2 }));
        assert_eq!(elect(&mut [NATURE, COMPUTER], 1), None, "not a person's seat");
    }

    /// A person behind a firewall is passed over while someone else could host; when every
    /// candidate is behind one, the first is chosen anyway. A seat already gone is skipped.
    #[test]
    fn firewalled_people_host_only_when_nobody_else_can() {
        let mut walled = person(1);
        walled.firewalled = true;
        let mut table = [NATURE, person(NO_SLOT), person(HOST_SLOT), walled, person(2)];
        assert_eq!(elect(&mut table, 3), Some(Outcome::Join { player: 4 }));
        assert_eq!(table[3].slot, 1, "the local seat keeps its slot");
        let mut alone = [NATURE, person(HOST_SLOT), walled];
        assert_eq!(elect(&mut alone, 2), Some(Outcome::Host { reconnects: 0 }));
        let mut other = walled;
        other.slot = 2;
        let mut both = [NATURE, person(HOST_SLOT), other, walled];
        assert_eq!(elect(&mut both, 3), Some(Outcome::Join { player: 2 }));
    }

    /// The new host accepts the expected reconnections and no more, remembers the lowest game
    /// counter, cuts a long wait to 3 s once all are back, and resumes past its deadline.
    #[test]
    fn the_new_host_waits_for_the_others_then_resumes() {
        let mut wait = Reconnects::start(2, 900, 10_000);
        assert!(!wait.poll(29_999) && !wait.poll(30_000), "the 20 s window");
        assert_eq!(wait.request(3, 897, 3, 12_000), Some(Welcome { slot: 3, player: 3 }));
        assert_eq!(wait.request(1, 899, 5, 13_000), Some(Welcome { slot: 1, player: 5 }));
        assert_eq!(wait.request(4, 800, 4, 13_000), None, "nobody else expected");
        assert_eq!(wait.lowest(), 897);
        assert!(!wait.poll(16_000), "cut to 13 + 3 s");
        assert!(wait.poll(16_001) && wait.resumed());
        assert!(!wait.poll(17_000), "once");
        assert_eq!(wait.players(), 3);
        let mut late = Reconnects::start(1, 5, 0);
        assert!(late.request(2, 5, 2, 18_000).is_some(), "under 3.5 s left: not cut");
        assert!(!late.poll(20_000) && late.poll(20_001));
        let mut empty = Reconnects::start(0, 5, 0);
        assert!(empty.resumed() && empty.request(2, 5, 2, 1).is_none(), "nobody to wait for");
        let mut lapsed = Reconnects::start(2, 7, 0);
        assert!(lapsed.poll(20_001) && lapsed.request(2, 7, 2, 20_002).is_none());
    }

    /// The resume tells everyone every person's slot, in seat order, then that the game
    /// restarts; a person who did not return is marked out on each peer, and the left message
    /// shows only where the peer still had them in a client's slot.
    #[test]
    fn the_resume_marks_absent_players_out() {
        let seats = [NATURE, person(NO_SLOT), person(HOST_SLOT), person(3), COMPUTER];
        let mut sent = [[0u8; 8]; 4];
        let mut count = 0;
        let total = resume(&seats, &mut |m| {
            sent[count][..m.len()].copy_from_slice(m);
            count += 1;
        });
        assert_eq!(total, 4);
        assert_eq!(sent[0][..7], [0, 0x7c, 0xff, 0xfe, 0, 1, 0xff]);
        assert_eq!(sent[1][..7], [0, 0x7c, 0xff, 0xfe, 0, 2, 0xfe]);
        assert_eq!(sent[3][..5], [0, 0x91, 0xff, 0xfe, 0]);
        let mut peer = [NATURE, person(4), person(HOST_SLOT), person(3), COMPUTER];
        let left = apply_slot_info(&mut peer, 1, NO_SLOT, 3, false).unwrap();
        assert_eq!(left, SlotInfoEffects { left: true, out: true, resumed: false });
        let again = apply_slot_info(&mut peer, 1, NO_SLOT, 3, false).unwrap();
        assert_eq!(again, SlotInfoEffects { left: false, out: false, resumed: false });
        let host = apply_slot_info(&mut peer, 3, 3, 3, true).unwrap();
        assert!(host.resumed && !host.out);
        assert_eq!(apply_slot_info(&mut peer, 9, 1, 3, true), None);
    }

    /// The ping's grades at each bound, the halved round trip across a clock wrap, the
    /// statistic's bytes, and the check's period.
    #[test]
    fn pings_are_graded_as_the_original_grades_them() {
        let grades = [(0, 1.0), (50, 1.0), (51, 0.8), (150, 0.8), (151, 0.6), (250, 0.6)];
        for (half, grade) in grades {
            assert_eq!(f32::from_bits(ping_quality(half)), grade, "{half}");
        }
        assert_eq!(f32::from_bits(ping_quality(251)), 0.4);
        assert_eq!(f32::from_bits(ping_quality(500)), 0.4);
        assert_eq!(f32::from_bits(ping_quality(501)), 0.2);
        assert_eq!(f32::from_bits(ping_quality(750)), 0.2);
        assert_eq!(ping_quality(751), 0);
        assert_eq!(half_round_trip(u32::MAX - 9, 91), 50);
        let stat = PingStat { block: 2, quality: ping_quality(10) };
        assert_eq!(stat.encode(), [0, 0x7a, 0xff, 0xfe, 0, 2, 0, 0, 0x80, 0x3f]);
        assert!(!ping_due(1_000, 4_000) && ping_due(1_000, 4_001));
        assert!(ping_due(u32::MAX - 10, 2_990));
    }
}
