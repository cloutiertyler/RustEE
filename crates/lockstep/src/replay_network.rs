//! What a replay keeps of a game over the original's protocol: each thing the network made this
//! peer's game do, in the order it did it ([`Step`]), and the run of one of them on a world
//! ([`apply`]). A peer logs them as it plays (`won::playing` in the app) and a playback runs the
//! same [`Feed`] through them, so it needs no network and reaches the same states: the start's
//! draw, who sits where, who was missing at the start, every communications tick's rate and
//! inputs, every physics tick, the saves and an election. Beside them stand the checksums, this
//! peer's and those a host was told, and what its vote found, so that a recording says by itself
//! after which tick another machine's game had parted from this one.
//!
//! A step is a byte of kind and its fields, little-endian. A damaged one is refused as it is
//! read ([`decode`]) or as it is run, never run halfway.

use crate::Players;
use crate::original_engine::FROM_HOST;
use crate::original_feed::{Feed, Turn};
use crate::original_orders::SLOTS;
use crate::original_server::TICK_BYTES_MAX;
use game::world::World;

/// The longest step: an opened tick's kind, rate, count and inputs.
pub const STEP_BYTES_MAX: u32 = 3 + TICK_BYTES_MAX;
const _: () = assert!(STEP_BYTES_MAX >= 10, "room for a start");

/// One thing the network made a peer's game do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step<'s> {
    /// The peer's game begins: the world player it plays, the physics ticks its file had run
    /// and the world players people play, a bit each. Always the first.
    Begin { own: u8, loaded: u32, people: u32 },
    /// Network slot `slot` plays world player `player` from now on ([`Feed::seat`]).
    Seat { slot: u8, player: u8 },
    /// This peer hosts from now on, from the start or elected.
    Hosting,
    /// The start's draw (`World::draw_game_start`).
    Start,
    /// The start finds who is missing, of those `seated`, a bit each ([`Feed::absent_at_start`]).
    Absent { seated: u32 },
    /// A communications tick's rate and inputs ([`Feed::open`]).
    Open { rate: u8, count: u8, inputs: &'s [u8] },
    /// One physics tick ([`Feed::physics_tick`]), which the world's checksum follows.
    Tick,
    /// The game was saved (`World::game_saved`).
    Saved,
    /// A new host was elected ([`Feed::migrated`]).
    Migrated,
    /// This peer, elected, forgets every seat but its own ([`Feed::keep_only_host`]).
    KeepOnlyHost { own: u8 },
    /// This peer's own checksum for communications tick `number`, taken where this step stands:
    /// the original's (`World::original_checksum`), as the host's vote compares it.
    Summed { number: u32, checksum: u32 },
    /// What the player in network slot `slot` reported to this host for tick `number`.
    Reported { slot: u8, number: u32, checksum: u32 },
    /// The vote on tick `number` found the slots in `slots`, a bit each, out of sync. A joiner,
    /// told only to write its dump, has the dump's tick and no slots.
    OutOfSync { number: u32, slots: u16 },
    /// The host's request to save (0x64, `original_save`), which came between two ticks, whole.
    /// [`Step::Saved`] follows it when it is obeyed.
    SaveAsked { message: &'s [u8] },
}

/// Whether `player` can be a person's world player.
fn plays(player: u8) -> bool {
    let plays = player != 0 && u32::from(player) < SLOTS;
    assert!(!plays || player != FROM_HOST, "a world player, no network slot");
    assert!(player != 0 || !plays, "nobody plays nature");
    plays
}

/// Writes `step` into `out`; its length, or none when it does not fit.
pub fn encode(step: &Step<'_>, out: &mut [u8]) -> Option<u32> {
    let mut head = [0u8; 10];
    let (length, inputs): (usize, &[u8]) = match *step {
        Step::Begin { own, loaded, people } => {
            (head[0], head[1]) = (0, own);
            head[2..6].copy_from_slice(&loaded.to_le_bytes());
            head[6..10].copy_from_slice(&people.to_le_bytes());
            (10, &[])
        }
        Step::Seat { slot, player } => {
            head[..3].copy_from_slice(&[1, slot, player]);
            (3, &[])
        }
        Step::Hosting => {
            head[0] = 2;
            (1, &[])
        }
        Step::Start => {
            head[0] = 3;
            (1, &[])
        }
        Step::Absent { seated } => {
            head[0] = 4;
            head[1..5].copy_from_slice(&seated.to_le_bytes());
            (5, &[])
        }
        Step::Open { rate, count, inputs } => {
            head[..3].copy_from_slice(&[5, rate, count]);
            (3, inputs)
        }
        Step::Tick => {
            head[0] = 6;
            (1, &[])
        }
        Step::Saved => {
            head[0] = 7;
            (1, &[])
        }
        Step::Migrated => {
            head[0] = 8;
            (1, &[])
        }
        Step::KeepOnlyHost { own } => {
            head[..2].copy_from_slice(&[9, own]);
            (2, &[])
        }
        Step::Summed { number, checksum } => {
            head[0] = 10;
            head[1..5].copy_from_slice(&number.to_le_bytes());
            head[5..9].copy_from_slice(&checksum.to_le_bytes());
            (9, &[])
        }
        Step::Reported { slot, number, checksum } => {
            head[..2].copy_from_slice(&[11, slot]);
            head[2..6].copy_from_slice(&number.to_le_bytes());
            head[6..10].copy_from_slice(&checksum.to_le_bytes());
            (10, &[])
        }
        Step::OutOfSync { number, slots } => {
            head[0] = 12;
            head[1..5].copy_from_slice(&number.to_le_bytes());
            head[5..7].copy_from_slice(&slots.to_le_bytes());
            (7, &[])
        }
        Step::SaveAsked { message } => {
            head[0] = 13;
            (1, message)
        }
    };
    let total = length + inputs.len();
    let slot = out.get_mut(..total)?;
    slot[..length].copy_from_slice(&head[..length]);
    slot[length..].copy_from_slice(inputs);
    assert!(length >= 1, "a kind at least");
    assert!(inputs.is_empty() || matches!(head[0], 5 | 13), "only these carry messages");
    u32::try_from(total).ok().filter(|total| *total <= STEP_BYTES_MAX)
}

/// Reads a step back, whole and nothing after it; none for anything [`encode`] does not write.
pub fn decode(bytes: &[u8]) -> Option<Step<'_>> {
    let (&kind, body) = bytes.split_first()?;
    if body.len() >= crate::index(STEP_BYTES_MAX) {
        return None;
    }
    let word =
        |at: usize| body.get(at..at + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    let step = match (kind, body.len()) {
        (0, 9) => Step::Begin { own: body[0], loaded: word(1)?, people: word(5)? },
        (1, 2) => Step::Seat { slot: body[0], player: body[1] },
        (2, 0) => Step::Hosting,
        (3, 0) => Step::Start,
        (4, 4) => Step::Absent { seated: word(0)? },
        (5, 2..) => Step::Open { rate: body[0], count: body[1], inputs: &body[2..] },
        (6, 0) => Step::Tick,
        (7, 0) => Step::Saved,
        (8, 0) => Step::Migrated,
        (9, 1) => Step::KeepOnlyHost { own: body[0] },
        (10, 8) => Step::Summed { number: word(0)?, checksum: word(4)? },
        (11, 9) => Step::Reported { slot: body[0], number: word(1)?, checksum: word(5)? },
        (12, 6) => {
            Step::OutOfSync { number: word(0)?, slots: u16::from_le_bytes([body[4], body[5]]) }
        }
        (13, 1..) => Step::SaveAsked { message: body },
        _ => return None,
    };
    let fits = match step {
        Step::Begin { own, people, .. } => plays(own) && people & 1 == 0,
        Step::Seat { player, .. } => plays(player),
        Step::KeepOnlyHost { own } => plays(own),
        Step::Open { rate, count, inputs } => rate > 0 && (count > 0 || inputs.is_empty()),
        _ => true,
    };
    assert!(kind <= 13, "a kind");
    assert!(body.len() < bytes.len(), "the kind taken");
    fits.then_some(step)
}

/// Runs `step` on `world` as the recorded peer ran it. None when it cannot run there: before
/// any [`Step::Begin`], or for a player the world does not have. The world and `feed` are then as
/// they were.
pub fn apply(
    step: &Step<'_>,
    feed: &mut Feed,
    (world, players): (&mut World<'_>, &mut dyn Players),
) -> Option<()> {
    if feed.own == 0 && !matches!(step, Step::Begin { .. }) {
        return None;
    }
    let before = world.tick();
    match *step {
        Step::Begin { own, loaded, people } => {
            world.player(own)?;
            let premades = feed.premades;
            *feed = Feed::default();
            (feed.own, feed.loaded, feed.people) = (own, loaded, people);
            feed.premades = premades;
            world.set_hosting(false);
        }
        Step::Seat { slot, player } => feed.seat(slot, player),
        Step::Hosting => {
            feed.hosting = true;
            world.set_hosting(true);
        }
        Step::Start => world.draw_game_start(),
        Step::Absent { seated } => _ = feed.absent_at_start((world, players), seated),
        Step::Open { rate, count, inputs } => {
            let turn = Turn { rate, grant: 0, checksum: false, dump: false, count, inputs };
            feed.open(&turn, (world, players), &mut |_, _| {});
        }
        Step::Tick => feed.physics_tick((world, players), &mut |_, _| {}),
        Step::Saved => world.game_saved(),
        Step::Migrated => feed.migrated(world),
        Step::KeepOnlyHost { own } => {
            world.player(own)?;
            feed.keep_only_host(own);
        }
        // What the peers said of the game, which changes nothing in it.
        Step::Summed { .. }
        | Step::Reported { .. }
        | Step::OutOfSync { .. }
        | Step::SaveAsked { .. } => {}
    }
    let ticks = u32::from(matches!(step, Step::Tick));
    // The start runs the ticks a file owes (`World::run_owed_ticks`).
    let starts = matches!(step, Step::Absent { .. });
    assert!(starts || world.tick() == before + ticks, "only a physics tick moves time");
    assert!(u32::from(feed.own) < SLOTS, "a world player");
    Some(())
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use crate::fuzz::{Rng, mutate};

    const STEPS: [Step<'static>; 15] = [
        Step::Begin { own: 2, loaded: 77, people: 0b110 },
        Step::Seat { slot: 0xfe, player: 1 },
        Step::Hosting,
        Step::Start,
        Step::Absent { seated: 0b110 },
        Step::Open { rate: 20, count: 0, inputs: &[] },
        Step::Open { rate: 7, count: 1, inputs: &[5, 0x2b, 0xff, 0xfe, 3] },
        Step::Tick,
        Step::Saved,
        Step::Migrated,
        Step::KeepOnlyHost { own: 2 },
        Step::Summed { number: 463, checksum: 0x1234_5678 },
        Step::Reported { slot: 1, number: 463, checksum: 0x1234_5679 },
        Step::OutOfSync { number: 463, slots: 0b10 },
        Step::SaveAsked { message: &[40, 0x64, 0xff, 0xfe, 1] },
    ];

    /// Every step reads back as written, not with a byte missing or (but an opened tick, whose
    /// inputs run to the end) one more, and is not written where it does not fit.
    #[test]
    fn steps_read_back() {
        for step in STEPS {
            let mut out = [0u8; 32];
            let length = encode(&step, &mut out).unwrap() as usize;
            assert_eq!(decode(&out[..length]), Some(step));
            assert_eq!(encode(&step, &mut out[..length - 1]), None, "no room: {step:?}");
            if !matches!(step, Step::Open { .. } | Step::SaveAsked { .. }) {
                assert_eq!(decode(&out[..length - 1]), None, "cut: {step:?}");
                assert_eq!(decode(&out[..length + 1]), None, "longer: {step:?}");
            }
        }
        assert_eq!(decode(&[]), None);
        assert_eq!(decode(&[14]), None, "no such kind");
    }

    /// Fields no peer writes are refused: nature or a player past the last in a seat, a rate of
    /// 0 and inputs nobody counted.
    #[test]
    fn steps_no_peer_writes_are_refused() {
        for bytes in [&[1, 1, 0][..], &[1, 1, 17], &[9, 0], &[9, 200], &[5, 0, 0], &[5, 20, 0, 1]] {
            assert_eq!(decode(bytes), None, "{bytes:?}");
        }
        let nature_plays = [0, 1, 0, 0, 0, 0, 1, 0, 0, 0];
        assert_eq!(decode(&nature_plays), None, "people are no nature");
    }

    /// Damaged steps decode to something that encodes to the same bytes, or to nothing.
    #[test]
    fn damaged_steps_never_panic() {
        let mut rng = Rng::new(11);
        for round in 0..20_000usize {
            let mut out = [0u8; 32];
            let length = encode(&STEPS[round % STEPS.len()], &mut out).unwrap() as usize;
            let bytes = mutate(&mut rng, &out[..length]);
            if let Some(step) = decode(&bytes) {
                let mut again = std::vec![0u8; bytes.len()];
                assert_eq!(encode(&step, &mut again), u32::try_from(bytes.len()).ok());
                assert_eq!(again, bytes, "{step:?}");
            }
        }
    }
}
