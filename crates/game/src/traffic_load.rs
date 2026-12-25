//! A file's air traffic queues (`EEPlayer::Load` step 12, `EEAirTrafficControl::Load` 005435df,
//! `notes/players.md` 12) **[sure unless marked]**.
//!
//! Each player has two controls (`InitializeState_00557182`). Each holds, per airport it serves
//! (the key, the airport's id), the airplanes queued there in request order as pairs: the
//! airplane's id and its request, 1 to land and 0 to take off (`EEAirTrafficControl::Request`
//! 005428fb pushes `(airplane, kind)` at the back); then two words, the airports' room and the
//! airplanes' size (`+0x18`, `+0x1c`).
//!
//! **The port** keeps every place in one list (`crate::air_queues`): each listed airplane that
//! exists is queued at the airport that lists it, landing or taking off, in the file's order,
//! whatever airport is its own (its record's, [`World::restore_home_airports`]). Each airport is
//! stamped in the order its control lists it (`crate::air_controls`). An airport or airplane
//! the world lacks is skipped **[port]**. A queued airplane keeps the
//! clearance its record saved (`+0x336`, the seventh flag of `EEComplexUnit::Restore`'s step 6,
//! `scenario::players_fields::ComplexState`), which the unit's own load reads before the queues
//! are rebuilt, so an airplane cleared to land or take off goes on without asking again
//! (`behavior::airports`).

//!
//! **The two words** are taken as the file has them (005436d6 reads both and nothing counts them
//! again: `RestorePointers_00543b3a` drops a missing airport's key and leaves the room), then
//! moved by what joins and leaves. The original's own files hold words their units do not add up
//! to: in the campaign's Operation Sea Lion player 1's six airports have the room of seven, 105
//! for airplanes of 91, so it can still train one, and other files have sizes below 0. The port
//! derives both from the living airports and airplanes and keeps what each word had besides
//! ([`AirLoaded`]). A standing airport its control does not list (only maps this project's older
//! tools wrote have one: battle 17 of theme 7, whose Airports trained nothing in NeoEE) gives
//! its player no room so, though the port still lets airplanes land there **[port]**.

use crate::air_queues::Place;
use crate::behavior::airports::traffic;
use crate::world::{PLAYER_COUNT_MAX, World};
use scenario::players_fields as fields;

/// The air traffic controls a player has, kinds 1 and 2 (`crate::air_controls`).
const CONTROLS: usize = 2;
/// The words [`AirLoaded`] is saved in.
pub(crate) const LOADED_WORDS: usize = PLAYER_COUNT_MAX * CONTROLS * 2;

/// What each control's two words in the file, its room and its airplanes' size, had besides what
/// its living airports and airplanes made as the file was loaded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct AirLoaded([[[i32; 2]; CONTROLS]; PLAYER_COUNT_MAX]);

impl AirLoaded {
    /// A game from no file, or from one whose words are what its units make.
    pub(crate) const NONE: AirLoaded = AirLoaded([[[0; 2]; CONTROLS]; PLAYER_COUNT_MAX]);

    /// `player`'s control of `kind`: its room and size besides; none for a kind it has not.
    pub(crate) fn of(&self, player: u8, kind: i32) -> [i32; 2] {
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player slot");
        let at = usize::try_from(kind - 1).ok().filter(|at| *at < CONTROLS);
        assert!(at.is_some() || !(1..=2).contains(&kind), "kinds 1 and 2 have a control");
        at.map_or([0; 2], |at| self.0[usize::from(player)][at])
    }

    /// Both of `player`'s controls together.
    pub(crate) fn both(&self, player: u8) -> [i64; 2] {
        let [first, second] = [self.of(player, 1), self.of(player, 2)];
        let sums = [0, 1].map(|word| i64::from(first[word]) + i64::from(second[word]));
        assert!(sums[0].abs() <= 1 << 32, "two words");
        assert!(sums[1].abs() <= 1 << 32, "two words");
        sums
    }

    /// The words as saved and hashed; nothing for [`AirLoaded::NONE`].
    pub(crate) fn words(&self) -> impl Iterator<Item = u32> {
        let kept = if *self == AirLoaded::NONE { 0 } else { LOADED_WORDS };
        assert!(kept == 0 || kept == LOADED_WORDS, "all or nothing");
        assert!(LOADED_WORDS == self.0.as_flattened().as_flattened().len(), "every word");
        self.0
            .as_flattened()
            .as_flattened()
            .iter()
            .map(|word| u32::from_ne_bytes(word.to_ne_bytes()))
            .take(kept)
    }

    /// The words [`AirLoaded::words`] gave, back.
    pub(crate) fn from_words(words: &[u32; LOADED_WORDS]) -> AirLoaded {
        let mut loaded = AirLoaded::NONE;
        let places = loaded.0.as_flattened_mut().as_flattened_mut();
        assert_eq!(places.len(), words.len(), "a word each");
        for (place, word) in places.iter_mut().zip(words) {
            *place = i32::from_ne_bytes(word.to_ne_bytes());
        }
        assert!(loaded.0[0][0][0].to_ne_bytes() == words[0].to_ne_bytes(), "in order");
        loaded
    }
}

/// One of a player's 128 hash buckets of saved units.
type Bucket<'a> = scenario::persist::List<'a, fields::Unit<'a>>;

impl World<'_> {
    /// Every airplane in `chunk` given back the airport its record names (`+0x1d4`, the third of
    /// step 3's four references, which `EEComplexUnit::ResolveReferences` 005e6024 looks up with
    /// the others): where it lands and takes off from, though it waits in no queue. Returns how
    /// many had one.
    pub(crate) fn restore_home_airports(&mut self, chunk: &fields::Chunk<'_>) -> u32 {
        let mut homed = 0u32;
        let records = chunk.players.iter().flat_map(|p| p.player.roster.buckets);
        for record in records.flat_map(|bucket| bucket.iter()).filter(|u| u.present != 0) {
            let Some(airport) = record.complex_unit.map(|c| c.words_1cc[2]) else { continue };
            let named = scenario::players::Links::names(airport);
            let Some(home) = self.unit(airport).filter(|_| named) else { continue };
            let serves = home.alive && self.class_of(home).airport;
            let Some(at) = self.index_of(record.rts.unit_id).filter(|_| serves) else { continue };
            if self.class_of(&self.units[map(at)]).unit_class == crate::air_dispatch::AIRPLANE {
                self.units[map(at)].airport = Some(airport);
                homed += 1;
            }
        }
        assert!(homed <= self.unit_count, "each airplane once");
        homed
    }

    /// Keeps what each control's two words in `chunk` have besides the world's living airports
    /// and airplanes, all loaded by now ([`AirLoaded`]).
    pub(crate) fn restore_air_words(&mut self, chunk: &fields::Chunk<'_>) {
        self.air_loaded = AirLoaded::NONE;
        for (slot, player) in (0u8..).zip(chunk.players.iter()).take(PLAYER_COUNT_MAX) {
            if self.player(slot).is_none() {
                continue;
            }
            for (at, control) in player.player.air_traffic.iter().enumerate().take(CONTROLS) {
                let kind = if at == 0 { 1 } else { 2 };
                let (room, used) = self.air_traffic_derived(slot, kind);
                let besides =
                    |word: i32, made: u32| word.wrapping_sub(made.try_into().expect("bounded"));
                let [file_room, file_used] = control.words;
                self.air_loaded.0[usize::from(slot)][at] =
                    [besides(file_room, room), besides(file_used, used)];
                assert_eq!(
                    self.air_traffic_totals(slot, kind),
                    (i64::from(file_room), i64::from(file_used)),
                    "as the file has them"
                );
            }
        }
        assert!(chunk.players.count() == 0 || self.player_count() > 0, "a game's players");
    }

    /// Every player's queued airplanes in `chunk`, put in their airports' queues. Returns how
    /// many were queued.
    pub(crate) fn restore_air_traffic(&mut self, chunk: &fields::Chunk<'_>) -> u32 {
        let mut queued = 0u32;
        for (slot, player) in (0u8..).zip(chunk.players.iter()) {
            if self.player(slot).is_none() {
                continue;
            }
            for control in player.player.air_traffic.iter() {
                for key in control.keys.iter() {
                    let airport = self.index_of(key.key).filter(|a| self.units[map(*a)].alive);
                    let Some(airport) = airport else { continue };
                    // The file lists a control's airports in the order they joined it.
                    self.units[map(airport)].registered = self.next_registration();
                    let buckets = &player.player.roster.buckets;
                    for [airplane, kind] in key.pairs.iter() {
                        let Some(at) = self.index_of(airplane) else { continue };
                        let queue = if kind == 1 { traffic::LANDING } else { traffic::TAKEOFF };
                        let place = Place { airport: key.key, airplane, queue };
                        if !self.units[map(at)].alive || !self.air_queues.push(place) {
                            continue;
                        }
                        self.units[map(at)].cleared = clearance(buckets, airplane);
                        queued += 1;
                    }
                }
            }
        }
        // One that stands with no hit points and is on no list left it before the save.
        for at in 0..self.unit_count {
            let unit = &self.units[map(at)];
            if unit.spent() && unit.registered == 0 && self.class_of(unit).airport {
                self.units[map(at)].registered = crate::air_controls::LEFT;
            }
        }
        assert!(self.air_queues.all().len() >= map(queued), "a place each");
        assert!(queued == 0 || self.unit_count > 0, "airplanes of the world");
        queued
    }
}

/// The clearance (`+0x336`) of the airplane `id` as its record in its owner's list saved it,
/// from the record's hash bucket (`id % 128`); none for a record not found or not complex.
fn clearance(buckets: &[Bucket<'_>; fields::BUCKETS], id: u32) -> bool {
    let bucket = &buckets[crate::map::index(id % 128)];
    let record = bucket.iter().find(|u| u.present != 0 && u.rts.unit_id == id);
    let cleared = record.and_then(|u| u.complex_unit).is_some_and(|c| c.state.flags[CLEARED] != 0);
    assert!(record.is_none_or(|u| u.rts.unit_id == id), "the airplane's own record");
    assert!(!cleared || record.is_some(), "a record cleared it");
    cleared
}

/// The clearance's place among step 6's flags (`+0x33b`, `+0x334`, `+0x335`, `+0x337`,
/// `+0x33f`, `+0x33e`, `+0x336`, `+0x340`).
const CLEARED: usize = 6;
const _: () = assert!(fields::BUCKETS == 128, "the buckets of `unit_id % 128`");

/// A slot as an index.
fn map(index: u32) -> usize {
    crate::map::index(index)
}
