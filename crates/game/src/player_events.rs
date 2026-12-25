//! The players' event lists (`EEPPlayerEventList` at `player+0x928`, `EEPPlayerEvent`;
//! `notes/players.md` 13): the attacks (kind 1), whose sight the simulation reads, and the
//! alerts (kind 2) and flares (kind 3), which count toward the fifteen the trim keeps.
//!
//! Every hit on a unit on the map (`EEUnit::TakeDamage` 006172bc, after the owner's hook and
//! before the hit points fall) raises an event of kind 1 for the unit's owner
//! (`EEPPlayerEventList::RaiseEvent_0055edd2`): its point is the victim's tile, its seen point
//! the attacker's (the attacker's `+0x1e0` unit's when it names one, the victim's when there is
//! no attacker or its tile is off the map), and it lasts 15 s (`FUN_0055e9c5(1)`, the float at
//! `0x82c7cc`). Made, it is shown (`EEPPlayerEvent::Show_0055ea8b`): its owner sees the seen
//! tile through `SeeTileAtPoint_0055921b`, so the allies sharing its sight see it too, and the
//! event is pushed at the front of the list, newest first. Then the newest older event within
//! `0x6f` (squared tiles) of the new one's point is dropped if its time has run out
//! (`RemoveEvent_0055f2eb`, which does not unsee).
//!
//! Each player's upkeep (`EEPlayer::UpdateUpkeep` 0055c802, `UpdateAlerts_0055f4f7` with the
//! step's milliseconds `EEPhysics+0x98`) updates every event, newest first
//! (`EEPPlayerEvent::Update_0055ec02`): a shown attack is hidden (`Hide_0055e904`, the tile
//! unseen) as its time left crosses 10 s (15 s less 5 s, `0x82d29c`), compared strictly on both
//! sides, so with a step that divides 5 s it never does and the sight lasts the whole 15 s; the
//! time counts down while it is not below 0; and at 0 or below a shown attack is hidden. Then,
//! while the list holds more than fifteen and the oldest has run out, the oldest is dropped
//! (`TrimExpired_0055ef00`). A peace made mutual or a shared-sight change hides every shown
//! event of the players concerned and shows every event they list again, run out or not
//! (`SetDiplomaticStanceToward` 0055b8e1, `FUN_0055bbed`: `HideEvents_0055f342`,
//! `ShowEvents_0055efae`), where a peace broken leaves the events alone; a loaded game shows again those its file marks shown
//! (`RepairEvents_0055f396`).
//!
//! Alerts and flares go through the same raise (`MinimapFlare_0055eda6`, the point's seen point
//! -10000): an alert lasts 5 s (`FUN_0055e9c5(2)`, `0x82d29c`), a flare 15 s, neither is ever
//! shown (`Show_0055ea8b` acts on kind 1 only), the time of each counts down in the update, and
//! the search for an older event near the new one looks only at events of the same kind; a
//! flare skips it (the raise's last argument). An alert is the simulation's for a build its
//! owner cannot pay for (`EEUGBuildRepair::EnterInsufficientResources` 0060ca22) and a passenger
//! its transport will not let out (`EEMImmediateCargoUnload::Execute` 004b77fa); a flare for
//! the sender of one and each ally on its list (`EEMSendFlare::Execute` 004bd6db). The search's
//! result is the announcement: a new event finding a running one of its kind near it is listed
//! but not announced (`crate::alerts` keeps only the announced alerts for the view).
//!
//! **[port]** The list holds at most [`EVENTS_MAX`], where the original's deque grows; past them
//! the game stops. Every hit is listed, near a running event or not, so the list is about the
//! hits of the last 15 s: the user's 52 saved games hold up to 314 events for one player (eleven
//! of them more than 128), and up to 464 within a minute's play, but armies of 600 units for each
//! of eight players filled 2,048 within seconds. The lists live newest first in the back part of
//! their room, so that a new event moves none of the others.
//!
//! The alerts the interface raises for the local player alone (a garrison or unload cursor's
//! refusal, `GarrisonModeMouse_00658fc2`, `UnloadModeMouse_006591fc`) differ between the peers
//! in the original, and are not raised.

use crate::world::{PLAYER_COUNT_MAX, World};
use scenario::players::OFF_MAP;

/// Events a player's list holds at most **[port]**: 54 hits on one player at every tick of the
/// 15 s an event lasts. Past them the game stops.
pub const EVENTS_MAX: usize = 16_384;
/// The events the trim keeps, run out or not (`TrimExpired_0055ef00`: more than 15).
pub const KEPT: usize = 15;
/// The kinds (`+0x14`): an attack, an alert, a flare.
pub const ATTACK: i32 = 1;
pub const ALERT: i32 = 2;
pub const FLARE: i32 = 3;
/// How long an attack lasts (`FUN_0055e9c5(1)`: 15000.0 at `0x82c7cc`), as does every kind
/// but an alert.
pub const ATTACK_MILLISECONDS: f32 = 15_000.0;
/// How long an alert lasts (`FUN_0055e9c5(2)`: 5000.0 at `0x82d29c`).
pub const ALERT_MILLISECONDS: f32 = 5_000.0;
/// The string of an event with none (`Reset` 0055e8e1).
pub const NO_STRING: i32 = -1;
/// The time off its start after which an attack's sight goes (`0x82d29c`, 5000.0).
pub const SIGHT_MILLISECONDS: f32 = 5_000.0;
/// The squared tile distance within which an older event is the same place (`0x6f`).
pub const NEAR_SQUARED: i32 = 0x6f;

const _: () = assert!(EVENTS_MAX > KEPT && EVENTS_MAX <= u16::MAX as usize);

/// One event: its point (`+4`, `+8`), the tile its owner sees (`+0xc`, `+0x10`), its time
/// left in milliseconds (`+0x18`), whether it is shown (`+0x20`, an attack only), its kind
/// (`+0x14`) and its string (`+0x1c`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Event {
    pub at: (i32, i32),
    pub seen: (i32, i32),
    pub left: f32,
    pub shown: bool,
    pub kind: i32,
    pub string: i32,
}

impl Event {
    /// An attack with nothing set, which the raises and the empty list fill from.
    pub const BLANK: Event = Event {
        at: (0, 0),
        seen: (0, 0),
        left: 0.0,
        shown: false,
        kind: ATTACK,
        string: NO_STRING,
    };
}

/// The bytes of one [`Event`] in a save.
pub const EVENT_BYTES: usize = 29;

/// How long an event of `kind` lasts (`FUN_0055e9c5`): an alert 5 s, any other 15 s.
pub fn duration(kind: i32) -> f32 {
    let milliseconds = if kind == ALERT { ALERT_MILLISECONDS } else { ATTACK_MILLISECONDS };
    assert!(milliseconds > 0.0, "a time to run");
    assert!(kind != ALERT || milliseconds < ATTACK_MILLISECONDS, "an alert is the short one");
    milliseconds
}

impl Event {
    /// The event as bytes, for the save and the checksum.
    pub fn bytes(&self) -> [u8; EVENT_BYTES] {
        let mut out = [0u8; EVENT_BYTES];
        let words = [self.at.0, self.at.1, self.seen.0, self.seen.1];
        for (slot, word) in out.chunks_exact_mut(4).zip(words) {
            slot.copy_from_slice(&word.to_le_bytes());
        }
        out[16..20].copy_from_slice(&self.left.to_bits().to_le_bytes());
        out[20] = u8::from(self.shown);
        out[21..25].copy_from_slice(&self.kind.to_le_bytes());
        out[25..29].copy_from_slice(&self.string.to_le_bytes());
        assert!(self.left.is_finite(), "a time");
        assert!(!self.shown || self.kind == ATTACK, "only an attack is shown");
        assert!(out[20] <= 1, "a flag");
        out
    }

    /// The event from [`Event::bytes`]; `None` for bytes no event gives.
    pub fn from_bytes(bytes: &[u8; EVENT_BYTES]) -> Option<Event> {
        let word = |at: usize| i32::from_le_bytes(bytes[at..at + 4].try_into().expect("four"));
        let left = f32::from_bits(u32::from_le_bytes(bytes[16..20].try_into().expect("four")));
        let shown = match bytes[20] {
            0 => false,
            1 => true,
            _ => return None,
        };
        let (kind, string) = (word(21), word(25));
        if !left.is_finite() || (shown && kind != ATTACK) {
            return None;
        }
        let (at, seen) = ((word(0), word(4)), (word(8), word(12)));
        let event = Event { at, seen, left, shown, kind, string };
        assert_eq!(&event.bytes(), bytes, "a round trip");
        Some(event)
    }
}

/// One player's attacks, newest first: `count` of them from `start` on.
pub struct Events {
    list: [Event; EVENTS_MAX],
    start: u16,
    count: u16,
}

impl PartialEq for Events {
    /// The events alone: where in the room they lie says nothing.
    fn eq(&self, other: &Events) -> bool {
        self.all() == other.all()
    }
}

impl core::fmt::Debug for Events {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_list().entries(self.all()).finish()
    }
}

impl Events {
    /// No events. Built once, as part of the world's tables.
    #[allow(clippy::large_stack_arrays, reason = "built once, as part of the world")]
    pub const EMPTY: Events = Events { list: [Event::BLANK; EVENTS_MAX], start: 0, count: 0 };

    /// The events, newest first.
    pub fn all(&self) -> &[Event] {
        let start = usize::from(self.start);
        assert!(start + usize::from(self.count) <= EVENTS_MAX, "within the list");
        &self.list[start..][..usize::from(self.count)]
    }

    /// The events, newest first, to change.
    fn all_mut(&mut self) -> &mut [Event] {
        let start = usize::from(self.start);
        assert!(start + usize::from(self.count) <= EVENTS_MAX, "within the list");
        &mut self.list[start..][..usize::from(self.count)]
    }

    /// No events are left.
    pub(crate) fn clear(&mut self) {
        (self.start, self.count) = (0, 0);
        assert!(self.all().is_empty(), "none left");
    }

    /// Moves the events to `start` in their room.
    fn move_to(&mut self, start: usize) {
        let (from, count) = (usize::from(self.start), usize::from(self.count));
        assert!(start + count <= EVENTS_MAX, "within the list");
        self.list.copy_within(from..from + count, start);
        self.start = u16::try_from(start).expect("a place of the list");
    }

    /// Puts `event` at the front; the list must have room.
    fn push_front(&mut self, event: Event) {
        let count = usize::from(self.count);
        crate::room::place("events of a player", count, EVENTS_MAX);
        if self.start == 0 {
            self.move_to(EVENTS_MAX - count);
        }
        self.start -= 1;
        self.count += 1;
        self.all_mut()[0] = event;
        assert_eq!(self.all().len(), count + 1, "one more");
    }

    /// Drops the event at `at`.
    fn remove(&mut self, at: usize) {
        let count = usize::from(self.count);
        assert!(at < count, "an event of the list");
        self.all_mut().copy_within(at + 1..count, at);
        self.count -= 1;
        assert!(usize::from(self.count) < EVENTS_MAX, "one fewer");
    }

    /// Appends `event` at the back, as a file's events load (`FUN_0055f047`): no more of them
    /// than fit (`crate::load_room`).
    pub fn push_back(&mut self, event: Event) {
        let at = crate::room::place("events of a player", usize::from(self.count), EVENTS_MAX);
        if usize::from(self.start) + at == EVENTS_MAX {
            self.move_to(0);
        }
        self.count += 1;
        self.all_mut()[at] = event;
        assert!(usize::from(self.count) <= EVENTS_MAX, "within the list");
    }
}

/// The squared distance between two points (`FUN_00409914`), in the original's 32-bit words.
fn distance_squared(first: (i32, i32), second: (i32, i32)) -> i32 {
    let (dx, dy) = (first.0.wrapping_sub(second.0), first.1.wrapping_sub(second.1));
    let distance = dx.wrapping_mul(dx).wrapping_add(dy.wrapping_mul(dy));
    assert!(dx != 0 || dy != 0 || distance == 0, "a point is at no distance from itself");
    distance
}

/// What `Update_0055ec02` does to an attack with `elapsed` milliseconds: the new time left, and
/// whether the attack is hidden now (it is shown and its time crosses the cut, or runs out).
pub fn update(event: &Event, elapsed: f32) -> (f32, bool) {
    // `15000 - 5000` on the x87 stack, against the stored time and the time less the step,
    // both unrounded; f64 holds either exactly.
    let cut = f64::from(ATTACK_MILLISECONDS) - f64::from(SIGHT_MILLISECONDS);
    let left = f64::from(event.left);
    let crossing = cut < left && left - f64::from(elapsed) < cut;
    let after = if event.left >= 0.0 { event.left - elapsed } else { event.left };
    let hidden = event.shown && (crossing || after <= 0.0);
    assert!(after <= event.left, "time only runs down");
    assert!(!hidden || event.shown, "only a shown event hides");
    (after, hidden)
}

/// What of the attacker a blow is struck with (the object `TakeDamage` 006172bc is given).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Struck {
    /// The attacker itself: a direct weapon, a calamity, a ram.
    Itself,
    /// A projectile it launched, with [`crate::shots::Source::rebuilt_at`].
    Shot { rebuilt_at: Option<(u16, u16)> },
}

impl World<'_> {
    /// `player`'s attack events.
    pub fn events(&self, player: u8) -> &Events {
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player slot");
        let events = &self.events[usize::from(player)];
        assert!(usize::from(events.count) <= EVENTS_MAX, "within the list");
        events
    }

    /// `player` sees (or stops seeing) tile `seen`, with every player sharing its sight
    /// (`SeeTileAtPoint_0055921b` and `UnseeTileAtPoint_00555f79`); a tile off the map is
    /// nobody's. Its own first sights are tiles explored.
    fn event_sight(&mut self, player: u8, seen: (i32, i32), see: bool) {
        let (Ok(x), Ok(y)) = (u32::try_from(seen.0), u32::try_from(seen.1)) else { return };
        if u32::from(player) >= self.map.players() {
            return;
        }
        let viewers = self.sight_sharers(player) | 1 << player;
        let before = self.map.first_sights(u32::from(player));
        for viewer in crate::sharing::each_player(viewers).map(u32::from) {
            self.map.stamp_tile(viewer, x, y, see);
        }
        self.count_explored(player, before);
        assert!(viewers >> PLAYER_COUNT_MAX == 0, "viewers of the slots");
    }

    /// The hit on the unit at `index` by `attacker` (an id, 0 the world's first unit's; one the
    /// world lacks for none) raises its owner's attack event (`TakeDamage` 006172bc): the event sees the
    /// attacker's tile, or the victim's when there is no attacker or the attacker is off the
    /// map, as one aboard another is: its own `+0x1c` is asked (006174f7), and never its holder.
    /// Only a shot's launcher (`+0x1e0`) that has boarded another since is seen at its holder's
    /// tile (`+0x1d8`, 006174b5), and one rebuilt while its shot flew where it then stood
    /// ([`crate::shots::Source::rebuilt_at`]).
    pub(crate) fn raise_attack_event(&mut self, index: u32, attacker: u32, struck: Struck) {
        assert!(crate::map::index(index) < self.units.len(), "a unit slot");
        let victim = self.units[crate::map::index(index)];
        assert!(victim.alive, "a unit that takes damage");
        if victim.held {
            return;
        }
        let tile = |(x, y): (u32, u32)| {
            (i32::try_from(x).expect("a tile"), i32::try_from(y).expect("a tile"))
        };
        let at = tile(self.anchor(&victim));
        let found = self.index_of(attacker).map(|i| self.units[crate::map::index(i)]);
        let shot = struck != Struck::Itself;
        let on_map = found.and_then(|unit| match unit.ferry {
            crate::transport::Ferry::Carried { transport } if unit.held && shot => {
                self.unit(transport).copied().filter(|holder| !holder.held)
            }
            _ => Some(unit).filter(|unit| !unit.held),
        });
        let rebuilt = match struck {
            Struck::Shot { rebuilt_at } => rebuilt_at.map(|(x, y)| (i32::from(x), i32::from(y))),
            Struck::Itself => None,
        };
        let seen = rebuilt.or(on_map.map(|unit| tile(self.anchor(&unit)))).unwrap_or(at);
        let attack = Event { at, seen, kind: ATTACK, ..Event::BLANK };
        self.raise_event(victim.owner, attack, true);
    }

    /// A priest at `index` that starts on its goal's target tells the target's owner as of a blow
    /// (`EEUCBasicPriest::EnterAction` 00600267, `RaiseEvent_0055edd2` at 0060036e): the event is
    /// at the target's tile and sees the priest's. The entry reads the owner and the tile from
    /// the goal's unit (`+0x30`) with no test of its life, so one that fell while the goal waited
    /// in the queue, and one deleted since, is told of where it lay
    /// ([`World::target_body`]), and one aboard a transport off the map. Nor does it ask whose the
    /// target is or where the priest stands: a priest sent at itself tells its own player, and
    /// one aboard that takes its group's order (`World::reached`) is seen off the map.
    pub(crate) fn raise_conversion_event(&mut self, index: u32) {
        let priest = self.units[crate::map::index(index)];
        assert!(priest.alive, "a living priest");
        let Some(target) = self.target_body(&priest) else { return };
        let tile = |unit: &crate::units::Unit| {
            if unit.held {
                return (OFF_MAP, OFF_MAP);
            }
            let (x, y) = self.anchor(unit);
            (i32::try_from(x).expect("a tile"), i32::try_from(y).expect("a tile"))
        };
        let (at, seen) = (tile(&target), tile(&priest));
        let attack = Event { at, seen, kind: ATTACK, ..Event::BLANK };
        self.raise_event(target.owner, attack, true);
        let newest = &self.events(target.owner).all()[0];
        assert!(newest.seen == seen && newest.shown, "the owner sees the priest's tile");
    }

    /// An alert with `string` for `player` at tile `at` (`MinimapFlare_0055eda6` with kind 2);
    /// whether it is announced.
    pub(crate) fn raise_alert_event(&mut self, player: u8, at: (i32, i32), string: i32) -> bool {
        let alert = Event { at, seen: (OFF_MAP, OFF_MAP), kind: ALERT, string, ..Event::BLANK };
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player slot");
        assert!(at.0 != OFF_MAP || at.1 != OFF_MAP, "a point");
        self.raise_event(player, alert, true)
    }

    /// [`World::raise_alert_event`] for an order the port applies unit by unit where the
    /// original raises the alert once for the message: not again while the player's newest
    /// event is the same alert raised this tick (its time still whole, before the upkeep).
    pub(crate) fn raise_message_alert(&mut self, player: u8, at: (i32, i32), string: i32) {
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player slot");
        let newest = self.events[usize::from(player)].all().first().copied();
        let again = newest.is_some_and(|e| {
            e.kind == ALERT && e.at == at && e.string == string && e.left == ALERT_MILLISECONDS
        });
        if !again {
            let _ = self.raise_alert_event(player, at, string);
        }
        assert!(self.events[usize::from(player)].count > 0, "the alert is listed");
    }

    /// A flare for `player` at tile `at` (`MinimapFlare_0055eda6` with kind 3, no string and
    /// no search for one near it).
    pub(crate) fn raise_flare_event(&mut self, player: u8, at: (i32, i32)) {
        let flare = Event { at, seen: (OFF_MAP, OFF_MAP), kind: FLARE, ..Event::BLANK };
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player slot");
        let announced = self.raise_event(player, flare, false);
        assert!(announced, "a flare is always announced");
    }

    /// `RaiseEvent_0055edd2` for `event` of `player`, its time its kind's: with `search`, the
    /// newest older event of its kind near it is found first. Whether it is announced: not when
    /// that one is still running.
    fn raise_event(&mut self, player: u8, event: Event, search: bool) -> bool {
        let owner = usize::from(player);
        assert!(owner < PLAYER_COUNT_MAX, "a player slot");
        let (at, seen, kind) = (event.at, event.seen, event.kind);
        // The newest event of the kind at the same place, before the new one goes in front.
        let near = self.events[owner]
            .all()
            .iter()
            .position(|e| e.kind == kind && distance_squared(e.at, at) < NEAR_SQUARED)
            .filter(|_| search);
        // Made, shown (`ShowFresh_0055e9de`: an attack only), and pushed at the front.
        let shown = kind == ATTACK;
        if shown {
            self.event_sight(player, seen, true);
        }
        self.events[owner].push_front(Event { left: duration(kind), shown, ..event });
        let shifted = near.map(|n| n + 1).filter(|n| *n < usize::from(self.events[owner].count));
        let running = shifted.is_some_and(|n| self.events[owner].all()[n].left > 0.0);
        if let Some(n) = shifted.filter(|_| !running) {
            self.events[owner].remove(n);
        }
        assert_eq!(self.events[owner].all()[0].shown, shown, "an attack is shown");
        assert!(search || shifted.is_none(), "no search, nothing found");
        // An announced attack or flare is heard by the person it is for
        // (`EEPPlayerEventList::Announce` 0055f14c: 0x18d, or 8); the alert's is the app's
        // (`crate::alerts`). Never saved or hashed.
        if !running && kind != ALERT {
            let record = if kind == ATTACK { crate::noises::ATTACK } else { crate::noises::FLARE };
            self.note_announcement(record, player, at);
        }
        !running
    }

    #[cfg(test)]
    /// Every player's events, as its upkeep updates them (`UpdateAlerts_0055f4f7`): each
    /// event, newest first, then the trim.
    pub(crate) fn update_events(&mut self) {
        for player in 0..u8::try_from(PLAYER_COUNT_MAX).expect("a few slots") {
            self.update_events_of(player);
        }
        assert!(self.step.milliseconds > 0.0, "a step of game time");
    }

    /// Player `player`'s events in its upkeep (`UpdateAlerts_0055f4f7`).
    pub(crate) fn update_events_of(&mut self, player: u8) {
        let elapsed = self.step.milliseconds;
        let owner = usize::from(player);
        for at in 0..usize::from(self.events[owner].count) {
            let event = self.events[owner].all()[at];
            let (left, hidden) = update(&event, elapsed);
            if hidden {
                self.event_sight(player, event.seen, false);
            }
            let updated = &mut self.events[owner].all_mut()[at];
            (updated.left, updated.shown) = (left, event.shown && !hidden);
        }
        let events = &mut self.events[owner];
        while usize::from(events.count) > KEPT
            && events.all()[usize::from(events.count) - 1].left <= 0.0
        {
            events.remove(usize::from(events.count) - 1);
        }
        assert!(elapsed > 0.0, "a step of game time");
    }

    /// Hides every shown event of the players in `players` (`HideEvents_0055f342`), or with
    /// `show` shows every event they list (`ShowEvents_0055efae`), around a change of who
    /// shares sight with whom.
    pub(crate) fn events_sight(&mut self, players: u32, show: bool) {
        for player in crate::sharing::each_player(players) {
            let owner = usize::from(player);
            for at in 0..usize::from(self.events[owner].count) {
                let event = self.events[owner].all()[at];
                // `Show_0055ea8b` acts on an attack only; `Hide_0055e904` on a shown one.
                if event.shown != show && event.kind == ATTACK {
                    self.event_sight(player, event.seen, show);
                    self.events[owner].all_mut()[at].shown = show;
                }
            }
        }
        assert!(players >> PLAYER_COUNT_MAX == 0, "players of the slots");
    }

    /// A file's events for `player` (step 23, `FUN_0055f047`): in the file's order, newest
    /// first, the attacks it marks shown shown again (`RepairEvents_0055f396`, whose
    /// `ShowFresh` clears the flag of any other kind).
    pub(crate) fn restore_events(
        &mut self,
        player: u8,
        events: impl Iterator<Item = scenario::players_fields::Event>,
    ) {
        let owner = usize::from(player);
        assert!(owner < PLAYER_COUNT_MAX, "a player slot");
        self.events[owner].clear();
        for event in events {
            let kind = event.words[2];
            let kept = Event {
                at: (event.words[0], event.words[1]),
                seen: (event.tail[0], event.tail[1]),
                left: if event.float.is_finite() { event.float } else { 0.0 },
                shown: event.flag != 0 && kind == ATTACK,
                kind,
                string: event.tail[2],
            };
            self.events[owner].push_back(kept);
            if kept.shown {
                self.event_sight(player, kept.seen, true);
            }
        }
        assert!(usize::from(self.events[owner].count) <= EVENTS_MAX, "within the list");
    }

    /// Puts `event`, a save's, behind those `player` has (`crate::save`).
    pub(crate) fn put_back_event(&mut self, player: u8, event: Event) {
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player slot");
        self.events[usize::from(player)].push_back(event);
    }

    /// `player` has no events, before a save's are put back (`crate::save`).
    pub(crate) fn clear_events(&mut self, player: u8) {
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player slot");
        self.events[usize::from(player)].clear();
    }
}

impl Events {
    /// The number of events listed.
    pub fn len(&self) -> usize {
        usize::from(self.count)
    }

    /// Whether none is listed.
    pub fn is_empty(&self) -> bool {
        self.count == 0
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::{ALERT, ATTACK_MILLISECONDS, EVENT_BYTES, Event, FLARE, Struck, update};
    use crate::world::tests::Fixture;

    /// The update's cut, read from `Update_0055ec02`: with the standard 50 ms step the time
    /// lands on 10 s exactly, which is not strictly between, so the attack stays shown until it
    /// runs out; with a 75 ms step it crosses 10 s between two updates and hides there.
    #[test]
    fn the_cut_is_strict_on_both_sides() {
        for (elapsed, hides_at) in [(50.0f32, 300u32), (75.0, 67)] {
            let mut event = Event { left: ATTACK_MILLISECONDS, shown: true, ..Event::BLANK };
            let mut hidden_at = None;
            for step in 1..=400u32 {
                let (left, hidden) = update(&event, elapsed);
                (event.left, event.shown) = (left, event.shown && !hidden);
                if hidden && hidden_at.is_none() {
                    hidden_at = Some(step);
                }
            }
            assert_eq!(hidden_at, Some(hides_at), "a {elapsed} ms step");
            assert!(event.left <= 0.0, "run out");
        }
    }

    /// A blow struck by a unit aboard a transport itself, with no shot, shows the victim's own
    /// tile: the attacker's is -10000, and its holder is asked for a shot's launcher alone
    /// (006174a1 to 0061751b; mixed game 1120, tick 24,576: a unit aboard a ship hurt three of
    /// player 3's, on (68, 108), (68, 109) and (69, 111), and player 3 saw those tiles, where the
    /// port showed it the ship's three times). Its shot shows the transport's.
    #[test]
    fn a_blow_from_aboard_shows_the_victims_own_tile() {
        for (struck, seen) in
            [(Struck::Itself, (12, 12)), (Struck::Shot { rebuilt_at: None }, (16, 14))]
        {
            let mut fixture = Fixture::sized(24);
            fixture.players = 3;
            let mut world = fixture.world(5);
            let ship = world.spawn(1, 1, 16.5, 14.5, None).unwrap();
            let caster = world.spawn(1, 1, 18.5, 12.5, None).unwrap();
            let target = world.spawn(2, 1, 12.5, 12.5, None).unwrap();
            let index = world.index_of(target).unwrap();
            let at = world.index_of(caster).unwrap();
            let aboard = world.unit_mut(at);
            aboard.held = true;
            aboard.ferry = crate::transport::Ferry::Carried { transport: ship };
            world.raise_attack_event(index, caster, struck);
            let event = world.events(2).all()[0];
            assert_eq!((event.at, event.seen), ((12, 12), seen), "{struck:?}");
        }
    }

    /// The world's first unit has id 0, and a hit by it, an animal that turns on its hunter,
    /// shows its tile like any other's (006172bc, the event raised with the attacker's tile).
    #[test]
    fn a_hit_by_the_unit_of_id_0_shows_its_tile() {
        let mut fixture = Fixture::sized(24);
        fixture.players = 3;
        let mut world = fixture.world(5);
        let beast = world.spawn(0, 1, 16.5, 12.5, None).unwrap();
        let hunter = world.spawn(2, 1, 12.5, 12.5, None).unwrap();
        assert_eq!(beast, 0, "the first unit");
        let index = world.index_of(hunter).unwrap();
        world.raise_attack_event(index, beast, Struck::Itself);
        let event = world.events(2).all()[0];
        assert_eq!((event.at, event.seen), ((12, 12), (16, 12)), "the attacker's tile");
    }

    /// A hit gives its victim's owner the attacker's tile for the attack's 15 s, its allies
    /// sharing nothing here: player 2 sees the archer's tile the tick it is hit, keeps seeing it
    /// at 50 ms ticks until the time runs out, and then no longer.
    #[test]
    fn an_attack_shows_the_attackers_tile() {
        let mut fixture = Fixture::sized(24);
        fixture.players = 3;
        fixture.classes[1].line_of_sight = 1.0;
        let mut world = fixture.world(5);
        let archer = world.spawn(1, 1, 16.5, 12.5, None).unwrap();
        let target = world.spawn(2, 1, 12.5, 12.5, None).unwrap();
        let seen = |world: &crate::world::World<'_>| world.map.visibility(2, 16, 12) >= 2;
        assert!(!seen(&world), "out of the target's sight");
        let index = world.index_of(target).unwrap();
        world.raise_attack_event(index, archer, Struck::Itself);
        assert!(seen(&world), "the attacker's tile");
        assert_eq!(world.events(2).all()[0].seen, (16, 12));
        assert_eq!(world.events(2).all()[0].at, (12, 12));
        for _ in 0..299 {
            world.update_events();
        }
        assert!(seen(&world), "for the whole 15 s at the standard step");
        world.update_events();
        assert!(!seen(&world), "and no longer");
        assert_eq!(world.events(2).len(), 1, "kept, run out, below the fifteen");
    }

    /// A second hit near an attack that has run out drops the old one; near one still running
    /// both stay. Past fifteen, the run-out oldest go at the next update.
    #[test]
    fn near_run_out_events_give_way() {
        let mut fixture = Fixture::sized(24);
        fixture.players = 3;
        let mut world = fixture.world(5);
        let target = world.spawn(2, 1, 12.5, 12.5, None).unwrap();
        let index = world.index_of(target).unwrap();
        world.raise_attack_event(index, 0, Struck::Itself);
        world.raise_attack_event(index, 0, Struck::Itself);
        assert_eq!(world.events(2).len(), 2, "the first still runs");
        for _ in 0..300 {
            world.update_events();
        }
        world.raise_attack_event(index, 0, Struck::Itself);
        assert_eq!(world.events(2).len(), 2, "the newest run-out one gave way");
        for _ in 0..20 {
            world.raise_attack_event(index, 0, Struck::Itself);
        }
        assert_eq!(world.events(2).len(), 22, "none run out");
        for _ in 0..300 {
            world.update_events();
        }
        assert_eq!(world.events(2).len(), super::KEPT, "trimmed to fifteen");
    }

    /// Every hit is listed, so a list grows with the hits of the last 15 s: the user's saves
    /// hold up to 314 events for one player, which the list keeps and a save carries whole
    /// (its count two bytes since version 251). Past [`super::EVENTS_MAX`] the game stops.
    #[test]
    fn a_saves_largest_lists_are_kept() {
        let mut fixture = Fixture::sized(24);
        fixture.players = 3;
        let mut world = fixture.world(5);
        let target = world.spawn(2, 1, 12.5, 12.5, None).unwrap();
        let index = world.index_of(target).unwrap();
        for _ in 0..314 {
            world.raise_attack_event(index, 0, Struck::Itself);
        }
        assert_eq!(world.events(2).len(), 314, "every hit listed");
        let mut bytes = std::vec![0u8; 1 << 21];
        let length = crate::save::save(&world, &mut bytes).unwrap() as usize;
        let mut other = Fixture::sized(24);
        other.players = 3;
        let mut loaded = other.world(5);
        crate::save::load(&mut loaded, &bytes[..length]).unwrap();
        assert_eq!(loaded.events(2).all(), world.events(2).all(), "carried whole");
        for _ in 314..super::EVENTS_MAX {
            world.raise_attack_event(index, 0, Struck::Itself);
        }
        assert_eq!(world.events(2).len(), super::EVENTS_MAX, "up to the bound");
    }

    /// A hit and a flare are announced to the player they are for (`Announce` 0055f14c: sound
    /// 0x18d for an attack, 8 for a flare, and the minimap's flash at the event's tile), and a second hit near a running one is listed but
    /// not announced; an alert's sound is its own (`crate::alerts`), so none is noted here.
    #[test]
    fn announced_attacks_and_flares_are_noted_for_the_view() {
        let mut fixture = Fixture::sized(24);
        fixture.players = 3;
        let mut world = fixture.world(5);
        let target = world.spawn(2, 1, 12.5, 12.5, None).unwrap();
        let index = world.index_of(target).unwrap();
        world.raise_attack_event(index, 0, Struck::Itself);
        world.raise_attack_event(index, 0, Struck::Itself);
        world.raise_flare_event(1, (3, 3));
        assert!(world.raise_alert_event(2, (12, 12), 7));
        let heard: std::vec::Vec<(u16, u8, (f32, f32))> = world
            .noises()
            .since(0)
            .filter(|n| n.hearing == crate::noises::Hearing::Announced)
            .map(|n| (n.record, n.player, n.at()))
            .collect();
        let attack = (0x18d, 2, (12.0, 12.0));
        assert_eq!(heard, [attack, (8, 1, (3.0, 3.0))], "one attack, one flare, at their tiles");
    }

    /// Alerts and flares are listed with the attacks and count toward the fifteen the trim
    /// keeps (`TrimExpired_0055ef00`), so run-out attacks beyond them go; neither is shown, an
    /// alert lasts 5 s and a flare 15 s (`FUN_0055e9c5`); the near search looks at the event's
    /// own kind only, and a flare skips it.
    #[test]
    fn alerts_and_flares_count_toward_the_trim() {
        let mut fixture = Fixture::sized(24);
        fixture.players = 3;
        let mut world = fixture.world(5);
        let target = world.spawn(2, 1, 12.5, 12.5, None).unwrap();
        let index = world.index_of(target).unwrap();
        for _ in 0..10 {
            world.raise_attack_event(index, 0, Struck::Itself);
        }
        assert!(world.raise_alert_event(2, (12, 12), 7), "no alert near: announced");
        assert!(!world.raise_alert_event(2, (12, 13), 7), "a running alert near");
        for _ in 0..4 {
            world.raise_flare_event(2, (12, 12));
        }
        let events = world.events(2).all();
        assert_eq!(events.len(), 16, "every kind listed");
        assert_eq!((events[0].kind, events[0].shown, events[0].left), (FLARE, false, 15_000.0));
        assert_eq!((events[4].kind, events[4].left, events[4].string), (ALERT, 5_000.0, 7));
        for _ in 0..300 {
            world.update_events();
        }
        assert_eq!(world.events(2).len(), super::KEPT, "trimmed to fifteen, all kinds counted");
        assert!(world.events(2).all().iter().all(|e| !e.shown && e.left <= 0.0), "run out");
        let event = Event { kind: ALERT, string: 0x7c38, left: 1.5, ..Event::BLANK };
        assert_eq!(Event::from_bytes(&event.bytes()), Some(event), "saved with kind and string");
        let mut shown = event.bytes();
        shown[20] = 1;
        assert_eq!(Event::from_bytes(&shown), None, "only an attack is shown");
        assert_eq!(shown.len(), EVENT_BYTES);
    }

    /// Seeded raises (hits from three archers, alerts, flares), updates and sight changes: the
    /// list never passes its bound, only attacks are shown, and when every event has been hidden
    /// the tiles player 2 sees are exactly the ones it saw before, whatever the cap dropped on
    /// the way (each sight given is taken back once).
    #[test]
    fn seeded_events_see_and_unsee_in_balance() {
        for seed in 0..6u64 {
            let mut rng = crate::seeded::Seeded::new(seed + 40);
            let mut fixture = Fixture::sized(24);
            fixture.players = 3;
            let mut world = fixture.world(5);
            let target = world.spawn(2, 1, 12.5, 12.5, None).unwrap();
            let archers = [(16.5, 12.5), (12.5, 16.5), (20.5, 20.5)]
                .map(|(x, y)| world.spawn(1, 1, x, y, None).unwrap());
            let side = world.map().side();
            let seen_now = |world: &crate::world::World<'_>| {
                let mut tiles = std::vec::Vec::new();
                for y in 0..side {
                    for x in 0..side {
                        if world.map.visibility(2, x, y) >= 2 {
                            tiles.push((x, y));
                        }
                    }
                }
                tiles
            };
            let before = seen_now(&world);
            let index = world.index_of(target).unwrap();
            for step in 0..260 {
                match rng.below(10) {
                    0..=4 => world.raise_attack_event(
                        index,
                        archers[rng.below(3) as usize],
                        Struck::Itself,
                    ),
                    5 => {
                        world.raise_alert_event(
                            2,
                            (12 + rng.below(12) as i32, 12 + rng.below(12) as i32),
                            3,
                        );
                    }
                    6 => world.raise_flare_event(
                        2,
                        (12 + rng.below(12) as i32, 12 + rng.below(12) as i32),
                    ),
                    7 => world.events_sight(1 << 2, rng.below(2) == 0),
                    _ => world.update_events(),
                }
                let events = world.events(2);
                assert!(events.len() <= super::EVENTS_MAX, "seed {seed} step {step}");
                assert!(events.all().iter().all(|e| !e.shown || e.kind == super::ATTACK));
                for event in events.all() {
                    assert_eq!(Event::from_bytes(&event.bytes()), Some(*event), "a round trip");
                }
            }
            world.events_sight(1 << 2, false);
            assert!(world.events(2).all().iter().all(|e| !e.shown), "every event hidden");
            assert_eq!(seen_now(&world), before, "seed {seed}: every sight taken back");
        }
    }

    /// A peace made mutual hides and shows every event of both players again, run out or not
    /// (`SetDiplomaticStanceToward` 0055b8e1, 0055b9b3 to 0055ba4a); a peace broken leaves
    /// them alone (0055bab1 to 0055bb1f), so no run-out attack is seen again and the former
    /// ally keeps the tile of the attack shown as they parted.
    #[test]
    fn only_a_mutual_peace_shows_the_events_again() {
        let mut fixture = Fixture::sized(24);
        fixture.players = 3;
        let mut world = fixture.world(5);
        world.set_war(1, 2, true);
        world.set_war(2, 1, true);
        let target = world.spawn(2, 1, 12.5, 12.5, None).unwrap();
        let archer = world.spawn(1, 1, 30.5, 30.5, None).unwrap();
        let index = world.index_of(target).unwrap();
        world.raise_attack_event(index, archer, Struck::Itself);
        for _ in 0..301 {
            world.update_events();
        }
        let shown = |world: &crate::world::World<'_>| world.events(2).all()[0].shown;
        assert!(!shown(&world), "run out and hidden");
        world.set_war(1, 2, false);
        assert!(!shown(&world), "a peace of one side changes nothing");
        world.set_war(2, 1, false);
        assert!(shown(&world), "a mutual peace shows it again, run out or not");
        world.update_events();
        assert!(!shown(&world), "until the next update");
        world.set_war(2, 1, true);
        assert!(!shown(&world), "a peace broken does not");

        // An attack shown while they are allies, then the break: the archer is gone, so only
        // the event sees its tile.
        world.set_war(2, 1, false);
        world.update_events();
        let far = world.spawn(1, 1, 30.5, 12.5, None).unwrap();
        world.raise_attack_event(index, far, Struck::Itself);
        let far = world.index_of(far).unwrap();
        let before = world.map.visibility(1, 30, 12);
        world.sight(far, false);
        let event_alone = world.map.visibility(1, 30, 12);
        assert!(event_alone >= 2 && event_alone < before, "the ally sees through the event");
        world.sight(far, true);
        world.set_war(1, 2, true);
        assert!(shown(&world), "still shown");
        assert_eq!(world.map.visibility(1, 30, 12), before, "the former ally keeps the tile");
        for _ in 0..301 {
            world.update_events();
        }
        assert!(!shown(&world), "hidden for its owner");
        assert_eq!(world.map.visibility(1, 30, 12), before, "and not for the former ally");
        assert_eq!(world.map.visibility(2, 30, 12), 1, "the owner only explored it");
    }

    /// Bytes no event gives are refused: a time that is not a number, a shown alert, a flag
    /// that is neither 0 nor 1.
    #[test]
    fn bad_event_bytes_are_refused() {
        let good = Event { left: 100.0, ..Event::BLANK }.bytes();
        let mut nan = good;
        nan[16..20].copy_from_slice(&f32::NAN.to_bits().to_le_bytes());
        assert_eq!(Event::from_bytes(&nan), None, "a time");
        let mut infinite = good;
        infinite[16..20].copy_from_slice(&f32::INFINITY.to_bits().to_le_bytes());
        assert_eq!(Event::from_bytes(&infinite), None, "a finite time");
        let mut flag = good;
        flag[20] = 2;
        assert_eq!(Event::from_bytes(&flag), None, "a flag");
        assert!(Event::from_bytes(&good).is_some());
    }

    /// An event past the room stops the game: the oldest left out would still count in the
    /// original's list.
    #[test]
    #[should_panic(expected = "the events of a player are full")]
    fn an_event_past_the_room_stops_the_game() {
        let mut events = std::boxed::Box::new(super::Events::EMPTY);
        for _ in 0..=super::EVENTS_MAX {
            events.push_back(Event::BLANK);
        }
    }

    /// The list keeps its order through events in front, behind and taken from anywhere, also
    /// where they reach an end of the room, and is another's equal by its events alone.
    #[test]
    fn a_list_moves_in_its_room() {
        let event = |n: i32| Event { at: (n, 0), ..Event::BLANK };
        let mut events = std::boxed::Box::new(super::Events::EMPTY);
        let mut wanted = std::collections::VecDeque::new();
        let mut rng = crate::seeded::Seeded::new(5);
        for n in 0..4 * 32_768 {
            match rng.below(8) {
                0..5 => {
                    events.push_front(event(n));
                    wanted.push_front(event(n));
                }
                5 => {
                    events.push_back(event(n));
                    wanted.push_back(event(n));
                }
                _ if !wanted.is_empty() => {
                    let last = wanted.len() - 1;
                    let at = if n % 9 == 0 { last / 2 } else { last };
                    events.remove(at);
                    wanted.remove(at);
                }
                _ => {}
            }
            if wanted.len() > 600 {
                wanted.truncate(3);
                while events.all().len() > 3 {
                    events.remove(events.all().len() - 1);
                }
            }
            assert!(events.all().iter().eq(wanted.iter()), "event {n}");
        }
        let mut other = std::boxed::Box::new(super::Events::EMPTY);
        wanted.iter().for_each(|e| other.push_back(*e));
        assert_eq!(events, other, "the same events elsewhere in the room");
    }
}
