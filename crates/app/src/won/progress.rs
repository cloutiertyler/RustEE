//! The people's progress while a LAN game is built (`AdvanceLoadingProgress_006620a1`,
//! `EEMLoadPercent` 0x94): the loading screen's rows, this person's percentage told to the
//! others at every fifth of the way, and theirs shown as they arrive.
//!
//! `EEUIESSEOpen::ProcessEvent` (005d12ac) gives a row to each lobby block of kind 1 or 2 (a
//! person, or one who watches), in the blocks' order, when two or more people play; a row's
//! number is what the 0x94 names. The original's network runs on a thread of its own while the
//! game is built, and so does the port's ([`Serving`]): a build's stage can outlast the few
//! seconds a host waits for an acknowledgement before the game, after which it boots the slow
//! machine. Whatever is heard there besides the percentages is kept for the game's first frame
//! ([`Progress::take_host`], [`Progress::take_guest`]), in order.

use super::game::{Link, Started};
use lockstep::original_guest::{self, Outbox as Datagrams};
use lockstep::original_lobby::{self as lobby, PlayerInformation};
use lockstep::original_server::{self, Phase};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

/// The step between two percentages told (`0x14`).
const STEP: u32 = 20;
/// The most datagrams a joiner reads between two stages.
const DATAGRAMS_PER_STAGE: u32 = 64;

/// The loading screen's rows, this person's among them, and what else was heard.
#[derive(Debug, Default)]
pub struct Progress {
    /// Each row's name and colour (none, white, for one who watches); empty with one person.
    pub rows: Vec<(String, Option<u32>)>,
    own: u8,
    /// The percentage last reached (`DAT_00943328`).
    last: u32,
    host: Vec<original_server::Heard>,
    guest: Vec<original_guest::Heard<'static>>,
}

/// The rows of the loading screen for `blocks`, and which is block `own`'s.
fn rows_of(
    blocks: &[Option<PlayerInformation<'_>>],
    own: u8,
    colours: &[u32; 16],
) -> (Vec<(String, Option<u32>)>, u8) {
    assert!(blocks.len() <= usize::from(lobby::BLOCKS), "the lobby's blocks");
    let (mut rows, mut at) = (Vec::new(), 0);
    for block in blocks.iter().flatten() {
        if !matches!(block.kind, lobby::BLOCK_HUMAN | lobby::BLOCK_OBSERVER) {
            continue;
        }
        if block.index == u32::from(own) {
            at = u8::try_from(rows.len()).expect("sixteen blocks");
        }
        let colour = usize::try_from(block.colour).ok().and_then(|c| colours.get(c)).copied();
        let shown = colour.filter(|_| block.kind == lobby::BLOCK_HUMAN);
        rows.push((String::from_utf8_lossy(block.name).into_owned(), shown));
    }
    assert!(rows.is_empty() || usize::from(at) < rows.len(), "a row of them");
    (rows, at)
}

impl Progress {
    /// The rows of the game `link` is in, for the person of block `own`, `people` playing (a
    /// bit each).
    pub fn of(link: &Link, (own, people): (u8, u32), here: &Path) -> Progress {
        let blocks: Vec<Option<PlayerInformation<'_>>> = match link {
            Link::Host { hosted, .. } => {
                hosted.server.config().blocks.iter().copied().map(Some).collect()
            }
            Link::Guest { joined, .. } => {
                (0..lobby::BLOCKS).map(|b| joined.guest.block(b)).collect()
            }
        };
        let table = crate::skirmish::colour_table(here).unwrap_or_default();
        let colours = super::room::player_colours(&table);
        let (rows, own) = rows_of(&blocks, own, &colours);
        let rows = if people.count_ones() > 1 { rows } else { Vec::new() };
        let progress = Progress { rows, own, ..Progress::default() };
        assert!(progress.rows.len() != 1 || people.count_ones() > 1, "no row alone");
        assert!(progress.host.is_empty() && progress.guest.is_empty(), "nothing heard yet");
        progress
    }

    /// The build reached `percent`: past another fifth the others are told, and what arrived
    /// is read. Each row's percentage.
    pub fn advance(&mut self, link: &mut Link, percent: u32) -> Vec<i32> {
        let percent = percent.min(100);
        let told = self.last / STEP < percent / STEP && !self.rows.is_empty();
        self.last = percent;
        let reached = told.then(|| u8::try_from(percent).expect("at most 100"));
        link.pump_lobby();
        let percents = match link {
            Link::Host { hosted, .. } => {
                if let Some(percent) = reached
                    && hosted.server.phase() == Phase::Loading
                {
                    hosted.server.load_percent(self.own, percent);
                }
                self.host.extend(hosted.poll().0);
                *hosted.server.percents()
            }
            Link::Guest { joined, .. } => {
                if let Some(percent) = reached {
                    let mut out = Datagrams::default();
                    joined.guest.load_percent(self.own, percent, &mut out);
                    joined.send(&out);
                }
                joined.elapse();
                for _ in 0..DATAGRAMS_PER_STAGE {
                    let Some((datagram, _)) = joined.receive() else { break };
                    let mut out = Datagrams::default();
                    // Kept for the process, as a game is built once (`won::game`'s names are).
                    let datagram: &'static [u8] = Box::leak(datagram.into_boxed_slice());
                    let Ok(heard) = joined.guest.receive(datagram, &mut out) else { continue };
                    joined.send(&out);
                    if heard != original_guest::Heard::default() {
                        self.guest.push(heard);
                    }
                }
                *joined.guest.percents()
            }
        };
        let count = u32::try_from(self.rows.len()).expect("sixteen rows");
        let shown: Vec<i32> = (0..count).map(|row| i32::from(percents.row(row))).collect();
        assert_eq!(shown.len(), self.rows.len(), "a percentage a row");
        assert!(self.last <= 100, "a percentage");
        shown
    }

    /// What the host heard while it built, for its first frame.
    pub fn take_host(&mut self) -> Vec<original_server::Heard> {
        let heard = core::mem::take(&mut self.host);
        assert!(self.host.is_empty(), "taken once");
        assert!(heard.is_empty() || self.guest.is_empty(), "one side of the game");
        heard
    }

    /// What a joiner heard while it built, for its first frame.
    pub fn take_guest(&mut self) -> Vec<original_guest::Heard<'static>> {
        let heard = core::mem::take(&mut self.guest);
        assert!(self.guest.is_empty(), "taken once");
        assert!(heard.is_empty() || self.host.is_empty(), "one side of the game");
        heard
    }
}

/// How often the thread looks at the network while the game builds.
const LOOK: std::time::Duration = std::time::Duration::from_millis(5);
/// The thread's stack: what one look hears is kept by value.
const STACK_BYTES: usize = 16 << 20;

/// A started game whose connection is served by a thread of its own while its world is built.
#[derive(Debug)]
pub struct Serving {
    /// The loading screen's rows, as [`Progress`] has them.
    pub rows: Vec<(String, Option<u32>)>,
    thread: std::thread::JoinHandle<Started>,
    done: Arc<AtomicBool>,
    /// How far this person's build is, for the thread to tell.
    percent: Arc<AtomicU32>,
    /// Each row's percentage, as last heard.
    shown: Arc<Mutex<Vec<i32>>>,
}

impl Serving {
    /// Hands `started`'s connection to the thread until [`Serving::finish`].
    pub fn start(mut started: Started) -> Result<Serving, String> {
        let rows = started.progress.rows.clone();
        let (done, percent) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicU32::new(0)));
        let shown = Arc::new(Mutex::new(vec![0; rows.len()]));
        let (ending, reached, heard) = (done.clone(), percent.clone(), shown.clone());
        let serve = move || {
            while !ending.load(Ordering::Acquire) {
                let percent = reached.load(Ordering::Acquire);
                let percents = started.progress.advance(&mut started.link, percent);
                if let Ok(mut heard) = heard.lock() {
                    *heard = percents;
                }
                std::thread::sleep(LOOK);
            }
            started
        };
        let named = std::thread::Builder::new().name("lan-build".to_owned());
        let thread = named.stack_size(STACK_BYTES).spawn(serve).map_err(|e| e.to_string())?;
        let serving = Serving { rows, thread, done, percent, shown };
        assert!(!serving.done.load(Ordering::Acquire), "serving");
        assert!(serving.rows.len() <= usize::from(lobby::BLOCKS), "a row a block");
        Ok(serving)
    }

    /// The build reached `percent`, for the others to be told. Each row's percentage.
    pub fn advance(&self, percent: u32) -> Vec<i32> {
        assert!(percent <= 100, "a percentage");
        self.percent.store(percent, Ordering::Release);
        let shown = self.shown.lock().map_or_else(|_| Vec::new(), |shown| shown.clone());
        assert!(shown.len() <= self.rows.len(), "a percentage a row");
        shown
    }

    /// The game, once its world is built, its connection back with it.
    pub fn finish(self) -> Result<Started, String> {
        self.done.store(true, Ordering::Release);
        let started = self.thread.join().map_err(|_| "the network stopped".to_owned())?;
        assert!(started.own >= 1, "the person plays a world player");
        assert!(started.progress.last <= 100, "a percentage");
        Ok(started)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The people and the one who watches have rows, in the blocks' order, a computer and an
    /// open block none; the person's own row is counted among them.
    #[test]
    fn the_people_have_rows() {
        let block = |index: u32, kind: u32, name: &'static [u8]| {
            Some(PlayerInformation {
                index,
                kind,
                saved_kind: lobby::BLOCK_OPEN,
                name,
                unread: 0,
                colour: index,
                team: 0,
                citizens: 5,
                ready: 1,
                local: 0,
                last: 0,
            })
        };
        let blocks = [
            block(0, lobby::BLOCK_HUMAN, b"Host"),
            block(1, lobby::BLOCK_COMPUTER, b""),
            block(2, lobby::BLOCK_OBSERVER, b"Watcher"),
            block(3, lobby::BLOCK_OPEN, b""),
            None,
            block(5, lobby::BLOCK_HUMAN, b"Guest"),
        ];
        let colours = core::array::from_fn(|c| u32::try_from(c).unwrap() + 100);
        let (rows, own) = rows_of(&blocks, 5, &colours);
        let expected = [("Host", Some(100)), ("Watcher", None), ("Guest", Some(105))]
            .map(|(n, c)| (n.to_owned(), c));
        assert_eq!(rows, expected);
        assert_eq!(own, 2, "the third row");
        assert_eq!(rows_of(&[], 0, &colours), (Vec::new(), 0), "nobody");
    }
}
