//! Player alerts the simulation raises: a player event of kind 2 (`MinimapFlare_0055eda6` →
//! `RaiseAlert_0055edd2`, `crate::player_events`), which lasts 5 s (`FUN_0055e9c5(2)`, the
//! float at `0x82d29c`; the decompiler shows its x87 return as an integer) and, announced, for
//! the person plays sound 0x86, unless the last alert's sound still plays, and puts its string
//! on the chat log (`EEPPlayerEventList::Announce` 0055f14c, `notes/interface.md` 7.4).
//!
//! `RaiseAlert` lists every alert, but announces it only when no alert within `d² < 111` of its
//! point is still running; a run-out one there is removed. The announced alerts are the view's:
//! the world keeps the last few with their tick, and neither saves nor hashes them, as with
//! `crate::flares`; the events themselves are saved with the player's list.
//!
//! Raised: a build or repair the owner cannot pay for
//! (`EEUGBuildRepair::EnterInsufficientResources` 0060ca22), at the site's anchor tile, string
//! 10042 for a build and 31810 for a repair (`0x273a`, plus `0x5508` with the goal's repair
//! flag `+0x5a`), to the goal's player (`+0x38`, whose event list is `player+0x928`). A
//! passenger its transport will not let out (`EEMImmediateCargoUnload::Execute` 004b77fa) is
//! listed in the events alone (`World::alert_kept_aboard`): the app tells the person of it.
//!
//! Beside them, a Wonder's begun line (`EEUGBuildRepair::virtual_29` 0060d7a5): when a builder's
//! action begins a waiting foundation of a tech of kind 4 (a wonder, `dbtechtree` `kind`), every
//! person but its owner sees string 0x770e on the chat log, filled with the owner's name
//! (`player+0x28`) and the class's (`class+0x560`) (`FUN_00661f79` with 1), and every person,
//! the owner too, hears sound 0x3be when it is loaded (`FUN_00405a58`, `FUN_004d4a51`). The world keeps the last few as it
//! keeps the alerts.

use crate::world::{PLAYER_COUNT_MAX, World};

/// The alerts kept for the view: more than a frame's worth of ticks can raise.
pub const ALERTS_MAX: usize = 32;

/// The string of a build its owner cannot pay for.
pub const CANNOT_BUILD: u16 = 0x273a;
/// The string of a repair its owner cannot pay for (`0x273a + 0x5508`).
pub const CANNOT_REPAIR: u16 = 0x7c42;

const _: () = assert!(CANNOT_BUILD as u32 + 0x5508 == CANNOT_REPAIR as u32);
const _: () = assert!(CANNOT_BUILD == 10042 && CANNOT_REPAIR == 31810);

/// The string of a Wonder's begun line, and its sound.
pub const WONDER_BEGUN: u16 = 0x770e;
pub const WONDER_BEGUN_SOUND: u16 = 0x3be;

/// The Wonder lines kept for the view.
pub const WONDER_LINES_MAX: usize = 8;

/// The diplomacy lines kept for the view: a tribute's five amounts and a stance change are a
/// few lines a tick at most.
pub const DIPLOMACY_LINES_MAX: usize = 32;

/// What a diplomacy line announces: `EEMPayTribute::Execute` (004ba6be) tells the two players
/// of a tribute, and `EEMSetDiplomaticStance::Execute` (004bddcc) everyone of a stance change.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DiplomacyKind {
    /// `amount` of the stockpile slot `resource` (2 food, 3 wood, 4 stone, 5 gold, 6 iron).
    #[default]
    Tribute,
    /// The sender is now at war (`amount` 1) or at peace with the other player (0).
    Stance,
    /// The sender has a new result, `amount` 1 victory or 2 defeat
    /// (`EEPlayer::SetGameResult_0055bcea`), which everyone but the sender reads.
    Result,
    /// The sender resigned from the options form (`EEMResign::Execute` 004bb906), which
    /// everyone but the sender reads.
    Resigned,
}

/// One diplomacy event, for the view to put on the chat log as the original's executing
/// message does: the tick, the sender and the other player, and what happened.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DiplomacyLine {
    pub tick: u32,
    pub from: u8,
    pub to: u8,
    pub kind: DiplomacyKind,
    pub resource: u8,
    pub amount: u32,
}

/// A Wonder begun: the tick, its owner (who does not see the line) and its class.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WonderLine {
    pub tick: u32,
    pub owner: u8,
    pub class: u16,
}

/// An alert raised: the tick, the player it is for, the tile, and its string.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Alert {
    pub tick: u32,
    pub player: u8,
    pub tile: (u16, u16),
    pub string: u16,
}

/// The computer players' chat lines kept for the view.
pub const COMPUTER_LINES_MAX: usize = 8;

/// A computer player's chat line for one person (`EECPPlayerInteractionManager`'s send,
/// `FUN_00484eb3`, `crate::computer::chat`): the tick and game time it was asked at, the
/// computer player speaking, the person it is for (the original sends it only on the machine
/// where that player is the local person), its message (a `Language.dll` string base, to which
/// the interaction manager adds a line of ten) and how long it shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ComputerLine {
    pub tick: u32,
    pub at_ms: u32,
    pub speaker: u8,
    pub viewer: u8,
    pub message: u16,
    pub duration_ms: u32,
}

/// The last [`ALERTS_MAX`] alerts, oldest overwritten first, and how many were ever raised, so
/// the view can tell the new ones; the same for Wonder lines and computer players' lines.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Alerts {
    alerts: [Alert; ALERTS_MAX],
    count: u32,
    wonders: [WonderLine; WONDER_LINES_MAX],
    wonder_count: u32,
    diplomacy: [DiplomacyLine; DIPLOMACY_LINES_MAX],
    diplomacy_count: u32,
    computer_lines: [ComputerLine; COMPUTER_LINES_MAX],
    computer_line_count: u32,
    noises: crate::noises::Noises,
}

impl Alerts {
    /// How many alerts were raised since the world began.
    pub fn raised(&self) -> u32 {
        self.count
    }

    /// The alerts raised after the first `seen` (as [`Alerts::raised`] counted them), oldest
    /// first; those overwritten since are lost.
    pub fn since(&self, seen: u32) -> impl Iterator<Item = &Alert> {
        let ring = u32::try_from(ALERTS_MAX).expect("small");
        let first = seen.min(self.count).max(self.count.saturating_sub(ring));
        assert!(self.count - first <= ring, "a bounded ring");
        (first..self.count).map(move |n| &self.alerts[crate::map::index(n % ring)])
    }

    /// The Wonder lines after the first `seen` of all ever begun, oldest first, and how many
    /// were begun in all.
    pub fn wonder_lines_since(&self, seen: u32) -> (impl Iterator<Item = &WonderLine>, u32) {
        let ring = u32::try_from(WONDER_LINES_MAX).expect("small");
        let first = seen.min(self.wonder_count).max(self.wonder_count.saturating_sub(ring));
        assert!(self.wonder_count - first <= ring, "a bounded ring");
        let lines =
            (first..self.wonder_count).map(move |n| &self.wonders[crate::map::index(n % ring)]);
        (lines, self.wonder_count)
    }

    /// The diplomacy lines after the first `seen` of all ever raised, oldest first, and how
    /// many were raised in all; those overwritten since are lost.
    pub fn diplomacy_lines_since(&self, seen: u32) -> (impl Iterator<Item = &DiplomacyLine>, u32) {
        let ring = u32::try_from(DIPLOMACY_LINES_MAX).expect("small");
        let first = seen.min(self.diplomacy_count).max(self.diplomacy_count.saturating_sub(ring));
        assert!(self.diplomacy_count - first <= ring, "a bounded ring");
        let lines = (first..self.diplomacy_count)
            .map(move |n| &self.diplomacy[crate::map::index(n % ring)]);
        (lines, self.diplomacy_count)
    }

    fn push_diplomacy(&mut self, line: DiplomacyLine) {
        let ring = u32::try_from(DIPLOMACY_LINES_MAX).expect("small");
        let at = crate::map::index(self.diplomacy_count % ring);
        self.diplomacy[at] = line;
        self.diplomacy_count = self.diplomacy_count.wrapping_add(1);
        assert_eq!(self.diplomacy[at], line, "kept");
        assert!(self.diplomacy_count >= 1, "counted");
    }

    /// The computer players' lines after the first `seen` of all ever said, oldest first, and
    /// how many were said in all.
    pub fn computer_lines_since(&self, seen: u32) -> (impl Iterator<Item = &ComputerLine>, u32) {
        let ring = u32::try_from(COMPUTER_LINES_MAX).expect("small");
        let count = self.computer_line_count;
        let first = seen.min(count).max(count.saturating_sub(ring));
        assert!(count - first <= ring, "a bounded ring");
        let lines = (first..count).map(move |n| &self.computer_lines[crate::map::index(n % ring)]);
        (lines, count)
    }

    pub(crate) fn push_computer_line(&mut self, line: ComputerLine) {
        let ring = u32::try_from(COMPUTER_LINES_MAX).expect("small");
        let at = crate::map::index(self.computer_line_count % ring);
        self.computer_lines[at] = line;
        self.computer_line_count = self.computer_line_count.wrapping_add(1);
        assert_eq!(self.computer_lines[at], line, "kept");
        assert!(self.computer_line_count >= 1, "counted");
    }

    fn push_wonder(&mut self, line: WonderLine) {
        let ring = u32::try_from(WONDER_LINES_MAX).expect("small");
        let at = crate::map::index(self.wonder_count % ring);
        self.wonders[at] = line;
        self.wonder_count = self.wonder_count.wrapping_add(1);
        assert_eq!(self.wonders[at], line, "kept");
        assert!(self.wonder_count >= 1, "counted");
    }

    fn push(&mut self, alert: Alert) {
        let ring = u32::try_from(ALERTS_MAX).expect("small");
        let at = crate::map::index(self.count % ring);
        self.alerts[at] = alert;
        self.count = self.count.wrapping_add(1);
        assert_eq!(self.alerts[at], alert, "kept");
        assert!(self.since(0).count() <= ALERTS_MAX, "a bounded ring");
    }
}

impl World<'_> {
    /// The sounds the rules made, for the view (`crate::noises`).
    pub fn noises(&self) -> &crate::noises::Noises {
        &self.alerts.noises
    }

    /// A placed noise of `record` at `at` (`crate::noises`): never saved or hashed.
    pub(crate) fn note_noise(&mut self, record: u16, at: (f32, f32)) {
        let tick = self.tick();
        self.alerts.noises.place(tick, record, at);
    }

    /// An announced attack (`attack`) or flare for `player` (`crate::noises`), of an event at
    /// tile `at`.
    pub(crate) fn note_announcement(&mut self, record: u16, player: u8, at: (i32, i32)) {
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player slot");
        let tick = self.tick();
        self.alerts.noises.announce(tick, record, player, at);
    }

    /// The alerts kept for the view.
    pub fn alerts(&self) -> &Alerts {
        assert!(self.alerts.since(0).count() <= ALERTS_MAX, "a bounded ring");
        &self.alerts
    }

    /// Raises an alert with `string` for `player` at `tile`: listed with the player's events,
    /// and kept for the view when it is announced.
    pub(crate) fn raise_alert(&mut self, player: u8, tile: (u32, u32), string: u16) {
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player slot");
        assert!(tile.0 < self.map().side() && tile.1 < self.map().side(), "on the map");
        let at = (i32::try_from(tile.0).expect("on"), i32::try_from(tile.1).expect("on"));
        if !self.raise_alert_event(player, at, i32::from(string)) {
            return;
        }
        let tile = (u16::try_from(tile.0).expect("on"), u16::try_from(tile.1).expect("on"));
        let tick = self.tick();
        self.alerts.push(Alert { tick, player, tile, string });
    }

    /// Raises the diplomacy line of a tribute or a stance change `from` one player to another
    /// (`notes/players.md` 5): never saved or hashed, as the alerts are not.
    pub(crate) fn note_diplomacy(
        &mut self,
        (from, to): (u8, u8),
        kind: DiplomacyKind,
        (resource, amount): (u8, u32),
    ) {
        assert!(usize::from(from) < PLAYER_COUNT_MAX && usize::from(to) < PLAYER_COUNT_MAX);
        assert!(kind != DiplomacyKind::Stance || amount <= 1, "a stance is war or not");
        let tick = self.tick();
        self.alerts.push_diplomacy(DiplomacyLine { tick, from, to, kind, resource, amount });
    }

    /// A builder's action began the foundation at slot `site`: a Wonder's (its tech of kind 4)
    /// raises its begun line for every person but its owner.
    pub(crate) fn note_begun(&mut self, site: u32) {
        let unit = self.units()[crate::map::index(site)];
        let tech_id = self.kind(unit.owner, unit.class).tech_id;
        let wonder = crate::techs::find(self.rules.techs, tech_id).is_some_and(|t| t.kind == 4);
        assert!(unit.foundation, "a site that began");
        assert!(unit.hit_points >= 2, "begun at two hit points");
        if wonder {
            let line = WonderLine { tick: self.tick(), owner: unit.owner, class: unit.class };
            self.alerts.push_wonder(line);
        }
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::{ALERTS_MAX, Alert, Alerts};

    /// The ring keeps the last alerts and tells the view those after a count it has seen.
    #[test]
    fn the_view_reads_the_alerts_it_has_not_seen() {
        let mut alerts = Alerts::default();
        let alert = |n: u32| Alert { tick: n, player: 1, tile: (0, 0), string: 7 };
        for n in 0..3 {
            alerts.push(alert(n));
        }
        assert_eq!(alerts.raised(), 3);
        let ticks: std::vec::Vec<u32> = alerts.since(1).map(|a| a.tick).collect();
        assert_eq!(ticks, [1, 2], "the two after the first");
        for n in 3..40 {
            alerts.push(alert(n));
        }
        assert_eq!(alerts.since(0).count(), ALERTS_MAX, "the oldest are lost");
        assert_eq!(alerts.since(0).next().unwrap().tick, 40 - 32, "oldest kept first");
        assert_eq!(alerts.since(40).count(), 0, "nothing new");
    }

    /// A world's alert carries the tick, player, tile and string it was raised with, the
    /// ring keeps the last [`ALERTS_MAX`] and counts every one, and a view that has seen
    /// more than were raised sees none (`RaiseAlert` 0055edd2).
    #[test]
    fn a_world_raises_alerts_for_the_view() {
        use super::{CANNOT_BUILD, CANNOT_REPAIR};
        use crate::world::tests::Fixture;
        let mut fixture = Fixture::new();
        let mut world = fixture.world(1);
        assert_eq!(world.alerts().raised(), 0);
        world.raise_alert(1, (4, 5), CANNOT_BUILD);
        world.raise_alert(2, (11, 0), CANNOT_REPAIR);
        assert_eq!(world.events(1).all()[0].string, 10042, "listed with the player's events");
        let tick = world.tick();
        let all: std::vec::Vec<Alert> = world.alerts().since(0).copied().collect();
        assert_eq!(all[0], Alert { tick, player: 1, tile: (4, 5), string: 10042 });
        assert_eq!(all[1], Alert { tick, player: 2, tile: (11, 0), string: 31810 });
        assert_eq!(world.alerts().since(99).count(), 0, "more seen than raised");
        assert_eq!(world.alerts().since(2).count(), 0, "all seen");
    }

    /// A tribute and a stance change each raise a line for the view, never hashed, and the view
    /// reads those after the count it has seen.
    #[test]
    fn tributes_and_stances_raise_diplomacy_lines() {
        use super::{DiplomacyKind, DiplomacyLine};
        let mut alerts = Alerts::default();
        let line = |n: u32| DiplomacyLine { tick: n, from: 1, to: 2, ..Default::default() };
        for n in 0..3 {
            alerts.push_diplomacy(line(n));
        }
        let (lines, count) = alerts.diplomacy_lines_since(1);
        assert_eq!(count, 3);
        assert_eq!(lines.map(|l| l.tick).collect::<std::vec::Vec<_>>(), [1, 2]);
        for n in 3..40 {
            alerts.push_diplomacy(line(n));
        }
        assert_eq!(alerts.diplomacy_lines_since(0).0.count(), super::DIPLOMACY_LINES_MAX);
        assert_eq!(alerts.diplomacy_lines_since(40).0.count(), 0);
        assert_eq!(DiplomacyKind::default(), DiplomacyKind::Tribute);
    }

    /// An alert near a running alert of its player is listed but not announced, so the view
    /// does not keep it; once the first has run out (5 s, `FUN_0055e9c5(2)`) the next one there
    /// is announced and the run-out one removed (`RaiseAlert_0055edd2`).
    #[test]
    fn a_running_alert_near_holds_back_the_next() {
        use crate::world::tests::Fixture;
        let mut fixture = Fixture::new();
        let mut world = fixture.world(1);
        world.raise_alert(1, (0, 0), super::CANNOT_BUILD);
        world.raise_alert(1, (1, 0), super::CANNOT_BUILD);
        assert_eq!((world.alerts().raised(), world.events(1).len()), (1, 2), "listed, unsaid");
        world.raise_alert(1, (11, 11), super::CANNOT_BUILD);
        assert_eq!(world.alerts().raised(), 2, "far enough away: announced");
        for _ in 0..100 {
            world.update_events();
        }
        assert!(world.events(1).all().iter().all(|e| e.left <= 0.0), "5 s at 50 ms");
        world.raise_alert(1, (0, 1), super::CANNOT_REPAIR);
        assert_eq!((world.alerts().raised(), world.events(1).len()), (3, 3), "one gave way");
    }

    /// Exactly [`ALERTS_MAX`] alerts lose nothing; one more loses the first, and `since`
    /// reads from the oldest kept when the view's count is older than the ring.
    #[test]
    fn the_ring_loses_the_oldest_past_its_size() {
        let mut alerts = Alerts::default();
        let alert = |n: u32| Alert { tick: n, player: 0, tile: (1, 2), string: 9 };
        for n in 0..u32::try_from(ALERTS_MAX).unwrap() {
            alerts.push(alert(n));
        }
        assert_eq!(alerts.since(0).next().unwrap().tick, 0, "a full ring loses nothing");
        alerts.push(alert(32));
        assert_eq!(alerts.raised(), 33, "every one counted");
        assert_eq!(alerts.since(0).next().unwrap().tick, 1, "the first is lost");
        assert_eq!(alerts.since(0).count(), ALERTS_MAX);
        assert_eq!(alerts.since(32).map(|a| a.tick).collect::<std::vec::Vec<_>>(), [32]);
    }
}
