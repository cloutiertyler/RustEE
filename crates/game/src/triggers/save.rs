//! Saving the triggers' changing state, beside the world's (`crate::save`): the clock, each
//! trigger's switches and hold timer, each object's frozen membership, the members, the queued
//! effects, the messages waiting and showing, and the outcomes. The graph itself (conditions, effects, objects' queries, areas)
//! comes from the scenario, so a save loads into triggers loaded from the same one.
//!
//! Little-endian: `EETR`, a `u32` version, the shape (triggers, objects, member room, queue
//! room), then the fields in the order [`Triggers::save`] writes them; [`Triggers::restore`] reads
//! them back.

use super::extra::{Change, Extra};
use super::{Outcome, Span, Triggers};
use crate::save::{LoadError, SaveError};

pub const MAGIC: [u8; 4] = *b"EETR";
/// 3: the dialog queue and the message showing (`dialogs`), and its full count.
/// 4: the count of placements cut short (`Report::tiles_full`).
/// 5: the cinematic's speed, after its clock.
/// 6: in its place the speed the cinematic puts back (`Scene::restore_speed`): the world keeps
/// the speed itself.
/// 7: at the end, the areas' kept lists (`GetTiles`): each area's last use, listings and town
/// list, and the town tiles in use.
/// 8: each area's kept centre after its kept list (`GetCenterTile`, -10000 none).
/// 9: the classes effects named (`class_names`), at the end.
/// 10: the copies kept for a saved game (`extra`), at the end, and their full count.
/// 11: an aimed object's last listing has room for all it lists (`Object::listing_room`), where
/// it had [`OLDER_LISTING_ROOM`], and says how much; the rooms are no longer compared, so a build
/// with more reads a save made with less ([`Rooms`]).
pub const VERSION: u32 = 11;
/// The oldest version still read.
const OLDEST: u32 = 10;
/// The room each aimed object's last listing had before version 11.
const OLDER_LISTING_ROOM: u32 = 64;
/// An object's record: whether it is frozen, its span and its room, which version 11 added.
const OBJECT_BYTES: usize = OLDER_OBJECT_BYTES + 4;
const OLDER_OBJECT_BYTES: usize = 1 + 4 + 4;
/// An area's centre not yet asked (`+0x54`).
const NO_CENTRE: i32 = -10_000;

/// A cinematic's clock as saved: its start, when it was ended (`u32::MAX` for none) and its
/// speed, which divides and so must be positive.
fn scene_of(
    [start, ending, speed]: [u32; 3],
    cinematic: bool,
    clock_ms: f32,
) -> Result<super::Scene, LoadError> {
    let start_ms = f32::from_bits(start);
    let ending_ms = (ending != u32::MAX).then(|| f32::from_bits(ending));
    let speed = f32::from_bits(speed);
    let valid = |ms: f32| ms.is_finite() && (0.0..=clock_ms).contains(&ms);
    if !valid(start_ms) || ending_ms.is_some_and(|e| !valid(e) || !cinematic) {
        return Err(LoadError::Malformed);
    }
    let speeds = crate::time::SPEED_MIN..=crate::time::SPEED_MAX;
    if !speeds.contains(&speed) {
        return Err(LoadError::Malformed);
    }
    assert!(start_ms <= clock_ms, "begun by the clock");
    assert!(ending_ms.is_none() || cinematic, "only a cinematic ends");
    Ok(super::Scene { start_ms, ending_ms, end_asked: false, restore_speed: speed })
}

/// A copy as seven words: its effect, its change's kind, then the change's fields.
fn words_of(extra: &Extra) -> [u32; 7] {
    let (kind, fields) = match extra.change {
        Change::Whole => (0, [0; 5]),
        Change::Class { owner, class, attribute, operation, amount } => {
            (1, [u32::from(owner), u32::from(class), attribute, operation, amount])
        }
        Change::Population { player, amount } => (2, [u32::from(player), amount, 0, 0, 0]),
        Change::Player { player } => (3, [u32::from(player), 0, 0, 0, 0]),
    };
    let words = [extra.effect, kind, fields[0], fields[1], fields[2], fields[3], fields[4]];
    assert_eq!(words[0], extra.effect, "the effect first");
    assert!(words[1] <= 3, "a kind of change");
    words
}

/// The copy [`words_of`] wrote; a player past the slots is refused.
fn extra_of(words: [u32; 7]) -> Result<Extra, LoadError> {
    let player = u8::try_from(words[2])
        .ok()
        .filter(|p| usize::from(*p) < crate::world::PLAYER_COUNT_MAX)
        .ok_or(LoadError::Malformed)?;
    let change = match words[1] {
        0 => Change::Whole,
        1 => Change::Class {
            owner: player,
            class: u16::try_from(words[3]).map_err(|_| LoadError::Malformed)?,
            attribute: words[4],
            operation: words[5],
            amount: words[6],
        },
        2 => Change::Population { player, amount: words[3] },
        3 => Change::Player { player },
        _ => return Err(LoadError::Malformed),
    };
    let extra = Extra { effect: words[0], change };
    assert_eq!(extra.effect, words[0], "the effect it copies");
    assert!(usize::from(player) < crate::world::PLAYER_COUNT_MAX, "a slot");
    Ok(extra)
}

/// Where a save has the triggers' members: the stored ones, the aimed objects' rooms in the
/// order set aside (`Triggers::reserve_listings`), then those frozen in play. The rooms are as
/// large as the build that saved made them, so each member goes to its place in the rooms of now.
#[derive(Clone, Copy)]
struct Rooms<'r> {
    /// The save's record of each object, [`OBJECT_BYTES`] each, or [`OLDER_OBJECT_BYTES`] and
    /// [`OLDER_LISTING_ROOM`] a room.
    records: &'r [u8],
    older: bool,
}

/// One aimed object's room, in the save and now: where each starts and how much it holds.
#[derive(Clone, Copy)]
struct Room {
    saved: Span,
    now: Span,
}

impl<'r> Rooms<'r> {
    /// The record of the object at `index`: whether it is frozen, its span and its room.
    fn record(self, index: usize, object: &super::Object) -> Result<(bool, Span, u32), LoadError> {
        let bytes = if self.older { OLDER_OBJECT_BYTES } else { OBJECT_BYTES };
        let record = &self.records[index * bytes..(index + 1) * bytes];
        let word = |at: usize| {
            u32::from_le_bytes([record[at], record[at + 1], record[at + 2], record[at + 3]])
        };
        let aimed = object.listing_room > 0;
        let room = match (self.older, aimed) {
            (true, true) => OLDER_LISTING_ROOM,
            (true, false) => 0,
            (false, _) => word(9),
        };
        assert!(record.len() == bytes, "a whole record");
        if record[0] > 1 || (room > 0) != aimed {
            return Err(LoadError::Malformed);
        }
        Ok((record[0] == 1, Span { first: word(1), count: word(5) }, room))
    }

    /// The rooms, in order, each given to `visit` until it answers false; then the places past
    /// them, in the save and now.
    fn walk(
        self,
        objects: &[super::Object],
        visit: &mut dyn FnMut(Room) -> bool,
    ) -> Result<(u32, u32), LoadError> {
        let aimed = || objects.iter().filter(|o| o.listing_room > 0);
        let Some(start) = aimed().map(|o| o.members.first).min() else { return Ok((0, 0)) };
        let (mut saved, mut now) = (start, start);
        for _ in 0..aimed().count() {
            let next = |o: &super::Object| o.listing_room > 0 && o.members.first == now;
            let at = objects.iter().position(next).expect("the rooms follow one another");
            let (_, _, room) = self.record(at, &objects[at])?;
            let held = objects[at].listing_room;
            let both = Room {
                saved: Span { first: saved, count: room },
                now: Span { first: now, count: held },
            };
            if !visit(both) {
                break;
            }
            saved = saved.checked_add(room).ok_or(LoadError::Malformed)?;
            now += held;
        }
        assert!(saved >= start && now >= start, "forward");
        Ok((saved, now))
    }

    /// Where the member at `at` is now.
    fn place(self, objects: &[super::Object], at: u32) -> Result<u32, LoadError> {
        let start = objects.iter().filter(|o| o.listing_room > 0).map(|o| o.members.first).min();
        if start.is_none_or(|start| at < start) {
            return Ok(at);
        }
        let mut found = None;
        let (saved, now) = self.walk(objects, &mut |room| {
            let within = at - room.saved.first;
            if within < room.saved.count {
                found = Some((within < room.now.count).then_some(room.now.first + within));
            }
            found.is_none()
        })?;
        let past = || now.checked_add(at - saved);
        let place = found.unwrap_or_else(past).ok_or(LoadError::Malformed)?;
        assert!(start.is_none_or(|start| place >= start), "never among the stored");
        Ok(place)
    }
}

impl Triggers<'_> {
    /// The copies kept for a saved game ([`super::extra`]).
    fn read_extras<'b>(
        &mut self,
        take: &mut dyn FnMut(usize) -> Result<&'b [u8], LoadError>,
        write: bool,
    ) -> Result<(), LoadError> {
        let mut word = || -> Result<u32, LoadError> {
            let field = take(4)?;
            Ok(u32::from_le_bytes([field[0], field[1], field[2], field[3]]))
        };
        let count = word()?;
        let effects = self.storage.effects.len();
        if crate::map::index(count) > self.storage.extras.len() {
            return Err(LoadError::Malformed);
        }
        for at in 0..crate::map::index(count) {
            let mut words = [0u32; 7];
            for slot in &mut words {
                *slot = word()?;
            }
            let extra = extra_of(words)?;
            if crate::map::index(extra.effect) >= effects {
                return Err(LoadError::Malformed);
            }
            if write {
                self.storage.extras[at] = extra;
            }
        }
        if write {
            self.extras = count;
        }
        assert!(crate::map::index(count) <= self.storage.extras.len(), "checked above");
        assert!(!write || self.extras == count, "as many as were saved");
        Ok(())
    }

    fn shape(&self) -> [u32; 4] {
        let length = |n: usize| u32::try_from(n).expect("bounded");
        let shape = [
            self.triggers,
            length(self.storage.objects.len()),
            length(self.storage.members.len()),
            length(self.storage.pending.len()),
        ];
        assert!(crate::map::index(shape[0]) <= self.storage.triggers.len());
        assert!(shape[1] >= 1, "objects hold the built-in");
        shape
    }

    /// Writes the triggers' changing state into `out`; returns the bytes written.
    pub fn save(&self, out: &mut [u8]) -> Result<u32, SaveError> {
        let mut at = 0usize;
        let mut put = |field: &[u8]| {
            if let Some(slot) = out.get_mut(at..at + field.len()) {
                slot.copy_from_slice(field);
            }
            at += field.len();
        };
        put(&MAGIC);
        put(&VERSION.to_le_bytes());
        self.shape().iter().for_each(|s| put(&s.to_le_bytes()));
        put(&self.clock_ms.to_bits().to_le_bytes());
        put(&self.pass_ms.to_bits().to_le_bytes());
        put(&[u8::from(self.cinematic)]);
        put(&self.scene.start_ms.to_bits().to_le_bytes());
        put(&self.scene.ending_ms.map_or(u32::MAX, f32::to_bits).to_le_bytes());
        put(&self.scene.restore_speed.to_bits().to_le_bytes());
        self.outcomes.iter().for_each(|o| put(&[*o as u8]));
        put(&self.report.members_full.to_le_bytes());
        put(&self.report.pending_full.to_le_bytes());
        put(&self.report.dialogs_full.to_le_bytes());
        put(&self.report.tiles_full.to_le_bytes());
        put(&self.report.extras_full.to_le_bytes());
        for trigger in &self.storage.triggers[..crate::map::index(self.triggers)] {
            put(&[u8::from(trigger.active), u8::from(trigger.fired)]);
            put(&trigger.hold_start_ms.to_le_bytes());
        }
        for object in self.storage.objects.iter() {
            put(&[u8::from(object.frozen)]);
            put(&object.members.first.to_le_bytes());
            put(&object.members.count.to_le_bytes());
            put(&object.listing_room.to_le_bytes());
        }
        put(&self.members_used.to_le_bytes());
        self.storage.members[..crate::map::index(self.members_used)]
            .iter()
            .for_each(|m| put(&m.to_le_bytes()));
        put(&self.pending.to_le_bytes());
        for pending in &self.storage.pending[..crate::map::index(self.pending)] {
            put(&pending.effect.to_le_bytes());
            put(&pending.due_ms.to_le_bytes());
            put(&[u8::from(pending.cinematic)]);
        }
        put(&self.dialogs.showing_until_ms.map_or(u32::MAX, f32::to_bits).to_le_bytes());
        put(&self.dialogs.count.to_le_bytes());
        for dialog in self.waiting_dialogs() {
            put(&dialog.effect.to_le_bytes());
            put(&dialog.milliseconds.to_le_bytes());
            put(&[u8::from(dialog.cinematic)]);
            put(&dialog.unit.to_le_bytes());
        }
        put(&u32::try_from(self.storage.areas.len()).expect("bounded").to_le_bytes());
        for area in self.storage.areas.iter() {
            put(&area.listed_tick.to_le_bytes());
            put(&area.listings.to_le_bytes());
            put(&area.kept.first.to_le_bytes());
            put(&area.kept.count.to_le_bytes());
            let (x, y) = area.centre.unwrap_or((NO_CENTRE, NO_CENTRE));
            put(&x.to_le_bytes());
            put(&y.to_le_bytes());
        }
        put(&self.town_tiles_used.to_le_bytes());
        self.storage.town_tiles[..crate::map::index(self.town_tiles_used)]
            .iter()
            .for_each(|t| put(&t.to_le_bytes()));
        put(&self.names.to_le_bytes());
        for name in self.class_names() {
            put(&[name.owner]);
            put(&name.class.to_le_bytes());
            put(&name.effect.to_le_bytes());
        }
        put(&self.extras.to_le_bytes());
        for word in self.extras().iter().flat_map(words_of) {
            put(&word.to_le_bytes());
        }
        let length = u32::try_from(at).map_err(|_| SaveError::Small { needed: u32::MAX })?;
        if at > out.len() {
            return Err(SaveError::Small { needed: length });
        }
        assert!(length >= 8 + 16);
        assert_eq!(&out[..4], &MAGIC);
        assert!(crate::map::index(self.members_used) <= self.storage.members.len());
        assert!(crate::map::index(self.pending) <= self.storage.pending.len());
        Ok(length)
    }

    /// Restores a save into triggers loaded from the same scenario. Everything is checked
    /// before anything changes.
    pub fn restore(&mut self, bytes: &[u8]) -> Result<(), LoadError> {
        self.read(bytes, false)?;
        self.read(bytes, true)?;
        assert_eq!(&bytes[..4], &MAGIC);
        assert!(self.clock_ms >= 0.0 && self.pass_ms >= 0.0, "read checked the clocks");
        assert!(crate::map::index(self.members_used) <= self.storage.members.len());
        assert!(crate::map::index(self.pending) <= self.storage.pending.len());
        Ok(())
    }

    /// Checks a save as [`Triggers::restore`] would read it, changing nothing.
    pub(crate) fn check(&mut self, bytes: &[u8]) -> Result<(), LoadError> {
        let before = (self.clock_ms.to_bits(), self.pending, self.members_used);
        self.read(bytes, false)?;
        assert_eq!(before, (self.clock_ms.to_bits(), self.pending, self.members_used));
        assert!(bytes.len() >= 24, "a whole head was read");
        Ok(())
    }

    fn read(&mut self, bytes: &[u8], write: bool) -> Result<(), LoadError> {
        let mut at = 0usize;
        let mut take = |n: usize| -> Result<&[u8], LoadError> {
            let field = bytes.get(at..at + n).ok_or(LoadError::Truncated)?;
            at += n;
            Ok(field)
        };
        let word = |field: &[u8]| u32::from_le_bytes([field[0], field[1], field[2], field[3]]);
        let flag = |byte: u8| match byte {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(LoadError::Malformed),
        };
        let (magic, version) = (take(4)?, word(take(4)?));
        if magic != MAGIC || !(OLDEST..=VERSION).contains(&version) {
            return Err(LoadError::NotASave);
        }
        // The triggers and the objects are the scenario's; the rooms, for members and for queued
        // effects, are the build's, and what a save holds is checked against them as it is read.
        let [triggers, objects, _, _] = self.shape();
        let saved = [word(take(4)?), word(take(4)?), word(take(4)?), word(take(4)?)];
        if saved[..2] != [triggers, objects] {
            return Err(LoadError::Shape);
        }
        assert!(bytes.len() >= 24, "the magic, the version and the four-word shape were read");
        let clock_ms = f32::from_bits(word(take(4)?));
        let pass_ms = f32::from_bits(word(take(4)?));
        if !clock_ms.is_finite() || !pass_ms.is_finite() || clock_ms < 0.0 || pass_ms < 0.0 {
            return Err(LoadError::Malformed);
        }
        let cinematic = flag(take(1)?[0])?;
        let clock = [word(take(4)?), word(take(4)?), word(take(4)?)];
        let scene = scene_of(clock, cinematic, clock_ms)?;
        let mut outcomes = self.outcomes;
        for outcome in &mut outcomes {
            *outcome = match take(1)?[0] {
                0 => Outcome::Playing,
                1 => Outcome::Won,
                2 => Outcome::Lost,
                _ => return Err(LoadError::Malformed),
            };
        }
        let (members_full, pending_full) = (word(take(4)?), word(take(4)?));
        let (dialogs_full, tiles_full) = (word(take(4)?), word(take(4)?));
        let extras_full = word(take(4)?);
        if write {
            (self.clock_ms, self.pass_ms, self.cinematic, self.outcomes) =
                (clock_ms, pass_ms, cinematic, outcomes);
            self.scene = scene;
            (self.report.members_full, self.report.pending_full) = (members_full, pending_full);
            (self.report.dialogs_full, self.report.tiles_full) = (dialogs_full, tiles_full);
            self.report.extras_full = extras_full;
        }
        for index in 0..crate::map::index(self.triggers) {
            let (active, fired) = (flag(take(1)?[0])?, flag(take(1)?[0])?);
            let hold_start_ms = word(take(4)?);
            if write {
                let trigger = &mut self.storage.triggers[index];
                (trigger.active, trigger.fired, trigger.hold_start_ms) =
                    (active, fired, hold_start_ms);
            }
        }
        self.read_queries(&mut take, version < 11, write)?;
        self.read_names(&mut take, write)?;
        self.read_extras(&mut take, write)?;
        if at != bytes.len() {
            return Err(LoadError::Trailing);
        }
        assert!(at >= 8);
        assert!(!write || self.cinematic == cinematic);
        assert!(!write || self.outcomes == outcomes);
        Ok(())
    }

    /// The objects' memberships, the members, each put where it is kept now ([`Rooms`]), and the
    /// queued effects.
    fn read_queries<'b>(
        &mut self,
        take: &mut dyn FnMut(usize) -> Result<&'b [u8], LoadError>,
        older: bool,
        write: bool,
    ) -> Result<(), LoadError> {
        let word = |field: &[u8]| u32::from_le_bytes([field[0], field[1], field[2], field[3]]);
        let members_room = u32::try_from(self.storage.members.len()).expect("bounded");
        let bytes = if older { OLDER_OBJECT_BYTES } else { OBJECT_BYTES };
        let rooms = Rooms { records: take(self.storage.objects.len() * bytes)?, older };
        for index in 0..self.storage.objects.len() {
            let object = self.storage.objects[index];
            let (frozen, saved, _) = rooms.record(index, &object)?;
            let first = rooms.place(self.storage.objects, saved.first)?;
            let members = Span { first, count: saved.count };
            if object.listing_room > 0
                && (first != object.members.first || saved.count > object.listing_room)
            {
                return Err(LoadError::Malformed);
            }
            // Only a frozen membership is read; an unfrozen object's span waits to be
            // overwritten when it freezes, so it is restored as it was, unchecked.
            let overruns =
                members.first.checked_add(members.count).is_none_or(|end| end > members_room);
            if frozen && overruns {
                return Err(LoadError::Malformed);
            }
            assert!(!frozen || members.count == 0 || members.first < members_room);
            if write {
                (self.storage.objects[index].frozen, self.storage.objects[index].members) =
                    (frozen, members);
            }
        }
        let saved = word(take(4)?);
        let used = self.read_members(take, (rooms, saved), write)?;
        let pending = word(take(4)?);
        if crate::map::index(pending) > self.storage.pending.len() {
            return Err(LoadError::Malformed);
        }
        for index in 0..crate::map::index(pending) {
            let (effect, due_ms) = (word(take(4)?), word(take(4)?));
            let cinematic = match take(1)?[0] {
                0 => false,
                1 => true,
                _ => return Err(LoadError::Malformed),
            };
            // A queued effect may name one that does not exist; it is dropped when due, as
            // `run_due` drops it, so any index is kept.
            if write {
                self.storage.pending[index] =
                    super::Pending { effect, due_ms, cinematic, done: false };
            }
        }
        if write {
            (self.members_used, self.pending) = (used, pending);
        }
        self.read_dialogs(take, write)?;
        self.read_areas(take, write)?;
        assert!(used <= members_room);
        assert!(crate::map::index(pending) <= self.storage.pending.len());
        assert!(!write || self.members_used == used);
        Ok(())
    }

    /// The `saved` members, each room's put in the room of now; how many places that takes.
    fn read_members<'b>(
        &mut self,
        take: &mut dyn FnMut(usize) -> Result<&'b [u8], LoadError>,
        (rooms, saved): (Rooms<'_>, u32),
        write: bool,
    ) -> Result<u32, LoadError> {
        let objects = &*self.storage.objects;
        let members = &mut *self.storage.members;
        let most = u32::try_from(members.len()).expect("bounded");
        let mut read = |count: u32, now: Span| -> Result<(), LoadError> {
            for at in 0..count {
                let field = take(4)?;
                // Past an object's room is only what no listing of its reached.
                if write && at < now.count {
                    let member = u32::from_le_bytes([field[0], field[1], field[2], field[3]]);
                    members[crate::map::index(now.first + at)] = member;
                }
            }
            Ok(())
        };
        let aimed = objects.iter().filter(|o| o.listing_room > 0).map(|o| o.members.first);
        let stored = aimed.min().unwrap_or(saved);
        if stored > saved || stored > most {
            return Err(LoadError::Malformed);
        }
        read(stored, Span { first: 0, count: stored })?;
        let mut failed = None;
        let (past, now) = rooms.walk(objects, &mut |room| {
            let whole = room.saved.first.checked_add(room.saved.count).is_some_and(|e| e <= saved);
            failed = if whole {
                read(room.saved.count, room.now).err()
            } else {
                Some(LoadError::Malformed)
            };
            failed.is_none()
        })?;
        if let Some(error) = failed {
            return Err(error);
        }
        let (past, now) = (past.max(stored), now.max(stored));
        let rest = saved.checked_sub(past).ok_or(LoadError::Malformed)?;
        let used = now.checked_add(rest).filter(|u| *u <= most).ok_or(LoadError::Malformed)?;
        read(rest, Span { first: now, count: rest })?;
        assert!(used >= now, "forward");
        assert!(used <= most, "within the room");
        Ok(used)
    }

    /// When the message showing is done, and the messages waiting.
    fn read_dialogs<'b>(
        &mut self,
        take: &mut dyn FnMut(usize) -> Result<&'b [u8], LoadError>,
        write: bool,
    ) -> Result<(), LoadError> {
        let word = |field: &[u8]| u32::from_le_bytes([field[0], field[1], field[2], field[3]]);
        let until = word(take(4)?);
        let showing_until_ms = (until != u32::MAX).then(|| f32::from_bits(until));
        if showing_until_ms.is_some_and(|u| !u.is_finite() || u < 0.0) {
            return Err(LoadError::Malformed);
        }
        let count = word(take(4)?);
        if crate::map::index(count) > self.storage.dialogs.len() {
            return Err(LoadError::Malformed);
        }
        for at in 0..crate::map::index(count) {
            let (effect, milliseconds) = (word(take(4)?), word(take(4)?));
            let cinematic = match take(1)?[0] {
                0 => false,
                1 => true,
                _ => return Err(LoadError::Malformed),
            };
            let unit = word(take(4)?);
            if write {
                self.storage.dialogs[at] = super::Dialog { effect, milliseconds, cinematic, unit };
            }
        }
        if write {
            self.dialogs = super::dialogs::Dialogs { count, showing_until_ms };
        }
        assert!(crate::map::index(count) <= self.storage.dialogs.len(), "a bounded queue");
        assert!(!write || self.dialogs.count == count);
        Ok(())
    }

    /// The classes effects named, each once, by an effect the scenario has.
    fn read_names<'b>(
        &mut self,
        take: &mut dyn FnMut(usize) -> Result<&'b [u8], LoadError>,
        write: bool,
    ) -> Result<(), LoadError> {
        let word = |field: &[u8]| u32::from_le_bytes([field[0], field[1], field[2], field[3]]);
        let count = word(take(4)?);
        if crate::map::index(count) > super::CLASS_NAMES_MAX {
            return Err(LoadError::Malformed);
        }
        if write {
            self.names = 0;
        }
        for _ in 0..count {
            let owner = take(1)?[0];
            let class = take(2)?;
            let class = u16::from_le_bytes([class[0], class[1]]);
            let effect = word(take(4)?);
            if usize::from(owner) >= crate::world::PLAYER_COUNT_MAX
                || usize::from(class) >= crate::classes::CLASS_COUNT_MAX
                || crate::map::index(effect) >= self.storage.effects.len()
            {
                return Err(LoadError::Malformed);
            }
            if write {
                self.name_class(owner, class, effect);
            }
        }
        assert!(!write || self.names <= count, "a name each at most");
        assert!(crate::map::index(self.names) <= super::CLASS_NAMES_MAX, "one a class a player");
        Ok(())
    }

    /// The areas' kept lists (`GetTiles` 005aa1e1): each area's last use, listings and town
    /// list, and the town tiles in use, every town list inside them.
    fn read_areas<'b>(
        &mut self,
        take: &mut dyn FnMut(usize) -> Result<&'b [u8], LoadError>,
        write: bool,
    ) -> Result<(), LoadError> {
        let word = |field: &[u8]| u32::from_le_bytes([field[0], field[1], field[2], field[3]]);
        if crate::map::index(word(take(4)?)) != self.storage.areas.len() {
            return Err(LoadError::Shape);
        }
        let room = u32::try_from(self.storage.town_tiles.len()).expect("bounded");
        let mut spans_end = 0u32;
        for index in 0..self.storage.areas.len() {
            let (listed_tick, listings) = (word(take(4)?), word(take(4)?));
            let kept = Span { first: word(take(4)?), count: word(take(4)?) };
            let end = kept.first.checked_add(kept.count).ok_or(LoadError::Malformed)?;
            spans_end = spans_end.max(end);
            let signed = |field: u32| i32::from_ne_bytes(field.to_ne_bytes());
            let (x, y) = (signed(word(take(4)?)), signed(word(take(4)?)));
            let centre = (x != NO_CENTRE || y != NO_CENTRE).then_some((x, y));
            if write {
                let area = &mut self.storage.areas[index];
                (area.listed_tick, area.listings, area.kept) = (listed_tick, listings, kept);
                area.centre = centre;
            }
        }
        let used = word(take(4)?);
        if used > room || spans_end > used {
            return Err(LoadError::Malformed);
        }
        for index in 0..crate::map::index(used) {
            let tile = word(take(4)?);
            if write {
                self.storage.town_tiles[index] = tile;
            }
        }
        if write {
            self.town_tiles_used = used;
        }
        assert!(used <= room, "inside the storage");
        assert!(spans_end <= used, "every town list inside the words in use");
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A cinematic begun at any speed the game can be set to reads back with that speed, the
    /// slowest and the fastest included; a speed no game is set to is refused.
    #[test]
    fn a_cinematic_keeps_every_speed_the_game_takes() {
        let scene = |speed: f32| scene_of([0, u32::MAX, speed.to_bits()], true, 50.0);
        for speed in [crate::time::SPEED_MIN, 0.07, 1.0, crate::time::SPEED_MAX] {
            assert_eq!(scene(speed).unwrap().restore_speed, speed, "put back as it was");
        }
        for speed in [0.0, -1.0, 33.0, f32::NAN, f32::INFINITY] {
            assert!(scene(speed).is_err(), "no game's speed: {speed}");
        }
    }
}
