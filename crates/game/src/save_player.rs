//! A player's own records in the original's saved game, written from the world over those the
//! file it was loaded from holds (`EEPlayer::Save` 0055aaa8, `notes/saved-games-format.md` 6)
//! **[sure unless marked]**: the statistics, the air traffic controls' queues and the herds,
//! the upgrade levels and their queue, the events, the tribute records, the scenario's variables
//! and the result, which a game saved in play otherwise went back to as the file had them.
//!
//! **The statistics** (`EEPlayerStatistics::Save` 0055df33): all 31 rows, each its highest
//! value, its flag and its pairs. The world keeps every row's latest and highest values and the
//! epoch's pairs, and of rows 13 to 16 only how often they rose, which is all anything reads of
//! their pairs (`CountIncreases` 0055dd02). A row that still says what the file's says is left
//! as it was; another of one pair takes the latest value at the present time, and rows 13 to 16
//! pairs made up at the present time that rise as often and end on the latest value **[port]**.
//!
//! **The air traffic** (`EEAirTrafficControl::Save` 00543cf3): the two controls, each listing
//! its airports in the order they joined it, each with the airplanes that wait to land, front
//! first, then those that wait to take off, then the control's room and its airplanes' size.
//!
//! **The herds** (`EEHerd::Save` 0049ebf2), in their order. The words no code the port has
//! reads (`+0xb8`, `+0xc0`, `+0xe4`, `+0xd8`, `+0xc8`, `+0x94`) are the file's for a herd it
//! holds, and zero, as `Reset` 0049d31b leaves them, for one formed since.

use crate::behavior::airports::traffic;
use crate::herds::{GROWN, HERDS_MAX, Herd, NO_UNIT};
use crate::statistics::{EPOCH, HISTORY_FIRST, HISTORY_LAST, STATISTIC_COUNT, Statistics};
use crate::world::World;
use scenario::Error;
use scenario::persist::{Field, List, Run};
use scenario::players_fields::{
    self as fields, AirTraffic, ComplexUnit, ControlKey, Event as SavedEvent, Improvement,
    MaybeTree, Objective, PlayerBody, Statistics as Saved, StatisticsRow, Table, TechTree, Upgrade,
    Upgrades,
};

/// The air traffic controls a player has, kinds 1 and 2 (`crate::air_controls`).
const CONTROLS: usize = 2;
/// Airports one control's list is written with at most; a player never builds as many.
const AIRPORTS_MAX: usize = 512;
/// Classes one player's upgrade queues are written for at most, each an Upgrade under way.
const QUEUES_MAX: usize = 512;
/// The id a record writes for no unit.
const NONE: u32 = u32::MAX;
const _: () = assert!(NO_UNIT == NONE, "the herds' mark of none is the file's");

/// A player's saved statistics rows.
type Rows<'a> = List<'a, StatisticsRow<'a>>;

/// Memory lists are written into, one after another.
pub(crate) struct Pieces<'a> {
    pub(crate) rest: &'a mut [u8],
}

impl<'a> Pieces<'a> {
    /// `elements` as a list in the next piece.
    pub(crate) fn gather<T: Field<'a>, const SIGNED: bool>(
        &mut self,
        elements: impl Iterator<Item = T>,
    ) -> Result<List<'a, T, SIGNED>, Error> {
        let room = self.rest.len();
        let (list, rest) = List::gather(elements, core::mem::take(&mut self.rest))?;
        self.rest = rest;
        assert!(self.rest.len() <= room, "room only shrinks");
        assert!(list.count() == 0 || self.rest.len() < room, "elements take room");
        Ok(list)
    }

    /// `bytes` copied into the next piece.
    fn bytes(&mut self, bytes: &[u8]) -> Result<&'a [u8], Error> {
        let rest = core::mem::take(&mut self.rest);
        if rest.len() < bytes.len() {
            return Err(Error::OutputSmall);
        }
        let (piece, rest) = rest.split_at_mut(bytes.len());
        piece.copy_from_slice(bytes);
        self.rest = rest;
        assert_eq!(piece.len(), bytes.len(), "every byte");
        Ok(piece)
    }
}

impl World<'_> {
    /// Copies the players chunk `chunk` into `out` with each player's statistics, air traffic
    /// and herds as the world holds them, using `room` for the lists; returns its length.
    pub(crate) fn save_player_records(
        &self,
        chunk: &[u8],
        room: &mut [u8],
        out: &mut [u8],
    ) -> Result<u32, Error> {
        let mut written = 0usize;
        let length = scenario::rewrite::rewrite_players(chunk, out, &mut |slot, body, emit| {
            let Some(slot) = u8::try_from(slot).ok().filter(|s| self.player(*s).is_some()) else {
                return Ok(());
            };
            let mut pieces = Pieces { rest: &mut *room };
            let statistics = self.saved_statistics(slot, &body.statistics, &mut pieces)?;
            let air_traffic = self.saved_air_traffic(slot, &mut pieces)?;
            let objectives = self.saved_herds(slot, &body.objectives, &mut pieces)?;
            let upgrades = self.saved_upgrades(slot, &body.upgrades, &mut pieces)?;
            let improvements = self.saved_upgrade_queues(slot, &body.improvements, &mut pieces)?;
            let events = self.saved_events(slot, &body.events, &mut pieces)?;
            let mut made = PlayerBody { statistics, air_traffic, objectives, ..*body };
            (made.upgrades, made.improvements, made.events) = (upgrades, improvements, events);
            made.table = self.saved_tributes(slot, &mut pieces)?;
            made.tree = self.saved_tech_tree(slot, &mut pieces)?;
            self.save_player_words(slot, &mut made);
            written += 1;
            emit(&made)
        })?;
        assert!(written <= usize::from(self.player_count()), "a record a player");
        assert!(crate::map::index(length) <= out.len(), "inside the output");
        Ok(length)
    }

    /// Player `slot`'s tech tree (`World::saved_tree`), whole: the file lists only the techs
    /// that had a state when it was written, so one researched since has no entry there to mark,
    /// and neither it nor the count toward the next epoch would come back. A file may have no
    /// tree at all for a player (a new map of the editor's); in a game every player has one.
    fn saved_tech_tree<'a>(
        &self,
        slot: u8,
        pieces: &mut Pieces<'a>,
    ) -> Result<MaybeTree<'a>, Error> {
        let rest = core::mem::take(&mut pieces.rest);
        let length = self.saved_tree(slot, rest).ok_or(Error::OutputSmall)?;
        let (piece, rest) = rest.split_at_mut(crate::map::index(length));
        pieces.rest = rest;
        let tree = scenario::persist::read_whole::<TechTree<'a>>(piece)?;
        assert_eq!(tree.epochs[0], u32::from(self.player_state(slot).epoch), "the world's epoch");
        assert_eq!(tree.epoch_count, fields::EPOCH_COUNT, "every epoch");
        Ok(MaybeTree { flag: 1, tree: Some(tree) })
    }

    /// Player `slot`'s statistics over the `file`'s.
    fn saved_statistics<'a>(
        &self,
        slot: u8,
        file: &Saved<'a>,
        pieces: &mut Pieces<'a>,
    ) -> Result<Saved<'a>, Error> {
        let held = &self.player(slot).expect("a player in the game").statistics;
        let blank = StatisticsRow { word: 0, flag: 0, pairs: List::EMPTY };
        let mut rows = [blank; STATISTIC_COUNT];
        for (row, saved) in rows.iter_mut().zip(file.rows.iter()) {
            *row = saved;
        }
        let listed = crate::map::index(file.rows.count());
        let now = self.game_milliseconds();
        for (id, row) in (0u8..).zip(rows.iter_mut()) {
            if usize::from(id) >= listed {
                row.flag = u8::from((HISTORY_FIRST..=HISTORY_LAST).contains(&id));
            } else if says_the_same(held, id, row) {
                continue;
            }
            row.word = held.highest[usize::from(id)];
            row.pairs = if id == EPOCH {
                pieces.gather(held.epoch_history().iter().map(|p| [p.value, p.milliseconds]))?
            } else if (HISTORY_FIRST..=HISTORY_LAST).contains(&id) {
                pieces.gather(rising(held, id).map(|value| [value, now]))?
            } else {
                pieces.gather(core::iter::once([held.last(id), now]))?
            };
            assert!(says_the_same(held, id, row), "the row reads back as the world has it");
        }
        let rows: Rows<'a> = pieces.gather(rows.into_iter())?;
        assert_eq!(rows.count() as usize, STATISTIC_COUNT, "every row, as the original writes");
        Ok(Saved { rows, ..*file })
    }

    /// Player `slot`'s two air traffic controls.
    fn saved_air_traffic<'a>(
        &self,
        slot: u8,
        pieces: &mut Pieces<'a>,
    ) -> Result<List<'a, AirTraffic<'a>>, Error> {
        let mut controls = [AirTraffic { keys: List::EMPTY, words: [0; 2] }; CONTROLS];
        for (kind, control) in (1i32..).zip(controls.iter_mut()) {
            let mut keys = [ControlKey { key: 0, pairs: List::EMPTY }; AIRPORTS_MAX];
            let (mut count, mut last) = (0usize, None);
            while count < AIRPORTS_MAX {
                let Some(place) = self.airport_after(slot, kind, last) else { break };
                let id = self.units()[crate::map::index(place.1)].id;
                let landing = self.air_queues.queue(id, traffic::LANDING).map(|id| [id, 1]);
                let leaving = self.air_queues.queue(id, traffic::TAKEOFF).map(|id| [id, 0]);
                keys[count] = ControlKey { key: id, pairs: pieces.gather(landing.chain(leaving))? };
                (count, last) = (count + 1, Some(place));
            }
            let (room, used) = self.air_traffic_totals(slot, kind);
            let word = |total: i64| i32::try_from(total).unwrap_or(i32::MAX);
            let keys = pieces.gather(keys.into_iter().take(count))?;
            *control = AirTraffic { keys, words: [word(room), word(used)] };
        }
        let list = pieces.gather(controls.into_iter())?;
        assert_eq!(list.count() as usize, CONTROLS, "both controls");
        assert!(usize::from(slot) < crate::world::PLAYER_COUNT_MAX, "a player slot");
        Ok(list)
    }

    /// Player `slot`'s herds; the `file`'s where the world was lent no herds.
    #[allow(clippy::large_stack_arrays, reason = "one player's herds, made as a game saves")]
    fn saved_herds<'a>(
        &self,
        slot: u8,
        file: &List<'a, Objective<'a>>,
        pieces: &mut Pieces<'a>,
    ) -> Result<List<'a, Objective<'a>>, Error> {
        if self.herds().room() == 0 {
            return Ok(*file);
        }
        let mut records = [Objective::blank(); HERDS_MAX];
        let mut count = 0usize;
        for herd in self.herds().all().iter().filter(|h| h.owner == slot && h.member_count > 0) {
            let kept = file.iter().find(|r| r.half_a == herd.id);
            let record = herd_record(herd, kept.unwrap_or(Objective::blank()));
            let units = pieces.gather(herd.members().iter().map(|m| m.id))?;
            records[count] = Objective { units, ..record };
            count += 1;
        }
        let list = pieces.gather(records.into_iter().take(count))?;
        assert_eq!(list.count() as usize, count, "every herd of the player");
        assert!(count <= usize::from(self.herds().count), "the world's herds");
        Ok(list)
    }

    /// Player `slot`'s upgrade levels over the `file`'s records (steps 2 and 3,
    /// `crate::player_records`): a stat's level where it was bought since. A class the file
    /// lists no record for is left out **[port]**.
    fn saved_upgrades<'a>(
        &self,
        slot: u8,
        file: &Upgrades<'a>,
        pieces: &mut Pieces<'a>,
    ) -> Result<Upgrades<'a>, Error> {
        let raised = |record: Upgrade<'a>| {
            let class = u16::try_from(record.class_id).ok().filter(|c| self.class(*c).is_some());
            let Some(class) = class.filter(|c| self.has_upgrade(slot, *c)) else { return record };
            let mut levels = record.levels;
            for (level, bought) in levels.iter_mut().zip(self.kind(slot, class).bought) {
                let filed = u8::try_from(level.saturating_sub(1).max(0)).unwrap_or(u8::MAX);
                if filed != bought {
                    *level = i32::from(bought) + 1;
                }
            }
            Upgrade { levels, ..record }
        };
        let list = pieces.gather(file.upgrades.iter().map(raised))?;
        assert_eq!(list.count(), file.upgrades.count(), "a record each");
        assert!(usize::from(slot) < crate::world::PLAYER_COUNT_MAX, "a player slot");
        Ok(Upgrades { upgrades: Run::of(list), ..*file })
    }

    /// Player `slot`'s queued upgrades (step 18), class by class: the head's timer, the
    /// `file`'s own while it rounds up to what the world has, and the stats.
    fn saved_upgrade_queues<'a>(
        &self,
        slot: u8,
        file: &List<'a, Improvement<'a>>,
        pieces: &mut Pieces<'a>,
    ) -> Result<List<'a, Improvement<'a>>, Error> {
        let mut queues = [Improvement { key: 0, value: 0.0, items: List::EMPTY }; QUEUES_MAX];
        let mut count = 0usize;
        for class in 0..self.rules.classes.len() {
            let id = u16::try_from(class).expect("a class id");
            let kind = self.kind(slot, id);
            if kind.upgrade_queued == 0 || count == QUEUES_MAX {
                continue;
            }
            let key = u32::from(id);
            let left = kind.upgrade_milliseconds;
            let filed = file.iter().find(|q| q.key == key);
            let filed = filed.filter(|q| q.value == left);
            let stats = &kind.upgrade_queue[..usize::from(kind.upgrade_queued)];
            let stats = stats.iter().map(|stat| u32::from(*stat));
            // A longer queue than the port keeps stays whole while nothing of it was done.
            let kept = filed.filter(|q| q.items.iter().take(stats.len()).eq(stats.clone()));
            let full = stats.len() == crate::upgrades::QUEUE_MAX;
            let items = match kept.filter(|_| full) {
                Some(queue) => queue.items,
                None => pieces.gather(stats)?,
            };
            queues[count] = Improvement { key, value: filed.map_or(left, |q| q.value), items };
            count += 1;
        }
        let list = pieces.gather(queues.into_iter().take(count))?;
        assert_eq!(list.count() as usize, count, "every queue");
        assert!(usize::from(slot) < crate::world::PLAYER_COUNT_MAX, "a player slot");
        Ok(list)
    }

    /// Player `slot`'s events (step 23), the newest first (`World::restore_events`), and behind
    /// as many as the port keeps the `file`'s older ones, while no event came since.
    fn saved_events<'a>(
        &self,
        slot: u8,
        file: &List<'a, SavedEvent>,
        pieces: &mut Pieces<'a>,
    ) -> Result<List<'a, SavedEvent>, Error> {
        let events = self.events[usize::from(slot)].all();
        let saved = events.iter().map(|event| SavedEvent {
            words: [event.at.0, event.at.1, event.kind],
            float: event.left,
            flag: u8::from(event.shown),
            tail: [event.seen.0, event.seen.1, event.string],
        });
        let told = |event: SavedEvent| (event.words, event.float.to_bits());
        let same = file.iter().take(events.len()).map(told).eq(saved.clone().map(told));
        let older = if same { events.len() } else { usize::MAX };
        let list = pieces.gather(saved.chain(file.iter().skip(older)))?;
        assert!(list.count() as usize >= events.len(), "every event");
        assert!(usize::from(slot) < crate::world::PLAYER_COUNT_MAX, "a player slot");
        Ok(list)
    }

    /// Player `slot`'s tribute records (step 21): two rows of five words.
    fn saved_tributes<'a>(&self, slot: u8, pieces: &mut Pieces<'a>) -> Result<Table<'a>, Error> {
        let rows = &self.player(slot).expect("a player in the game").tributes;
        let cells = rows.iter().flatten().map(|cell| u32::from_ne_bytes(cell.to_ne_bytes()));
        let cells = Run::of(pieces.gather(cells)?);
        let table = Table { rows: 2, columns: 5, cells };
        assert_eq!(table.cells.count(), table.rows * table.columns, "every cell");
        assert_eq!(rows.len(), 2, "sent and received");
        Ok(table)
    }

    /// Player `slot`'s plain words: the scenario variables (step 1), whether it is out and its
    /// result (steps 4 and 22), its war state (step 14, `+0xa28`), the elevation bonus and the
    /// healing countdown (step 24).
    fn save_player_words(&self, slot: u8, record: &mut PlayerBody<'_>) {
        let at = usize::from(slot);
        record.words_a44 = self.variables[at].map(|word| u32::from_ne_bytes(word.to_ne_bytes()));
        let (result, out) = (u32::from(self.result_of(slot)), self.out(slot));
        if result != record.word_a30 || (result == 0 && out != (record.roster.flag_467 != 0)) {
            record.word_a30 = result;
            record.roster.flag_467 = u8::from(out);
            // `+0xb44`: gone before it was beaten.
            record.bytes[0] = u8::from(out && result == 0);
        }
        // The whole map seen and the player's sight (step 4's `+0x465` and `+0x466`).
        if (record.roster.flag_465 != 0) != self.sees_all(slot) {
            record.roster.flag_465 = u8::from(self.sees_all(slot));
        }
        if (record.roster.flag_466 != 0) != self.sight_on(slot) {
            record.roster.flag_466 = u8::from(self.sight_on(slot));
        }
        record.word_a28 = u32::from(self.war_state(slot));
        record.floats[0] = self.elevation_bonus[at];
        let left = whole(i32::try_from(self.wonder_powers[at].heal_milliseconds).unwrap_or(0));
        if whole(crate::scalar::ceiling(record.floats[1])) != left {
            record.floats[1] = left;
        }
        assert!(result <= 2, "none, victory or defeat");
        assert!(record.floats[0].is_finite(), "a bonus");
    }

    /// A herd member's own words in its `record`, as `crate::herd_load` reads them: its mother
    /// (`+0x1e4`), size (`+0x240`), next growth (`+0x314`) and next wander (`+0x310`); and its
    /// herd's id (`+0x200`, which `EEComplexUnit::Save` 005e6c29 writes as the herd's `+0xf6`,
    /// 0 for none). A unit in no herd keeps the file's mother and words.
    pub(crate) fn save_member(&self, id: u32, record: &mut ComplexUnit<'_>) {
        let Some(herd) = self.herd_of(id) else {
            record.counters[2] = 0;
            return;
        };
        let herd = &self.herds().all()[herd];
        record.counters[2] = u32::from(herd.id);
        let member = herd.members()[herd.position(id).expect("the herd holds it")];
        assert!(member.size > 0.0 && member.size <= GROWN, "a size factor");
        record.motion.float_a = member.size;
        (record.motion.words_a[1], record.motion.words_a[2]) = (member.grow_at, member.wander_at);
        // A file's 0 for none stays as it was, unless a load would take it for the first unit.
        let blank = record.counters[3] == 0 && !self.first_unit_complex();
        if !blank || member.mother != NO_UNIT {
            record.counters[3] = member.mother;
        }
        assert_eq!(member.id, id, "the member's own");
        assert_eq!(record.counters[2], u32::from(herd.id), "its herd's id");
    }
}

/// What a player's record takes from the game's set-up rather than its world: the name and
/// colour the lobby or the scenario gave it (`RTSPlayer::Save` 0055fdc0 writes `+0x44c` and the
/// colour), which the header carries too.
#[derive(Clone, Copy, Debug)]
pub struct Identity<'a> {
    pub name: &'a [u8],
    pub color: [f32; 3],
    /// The civilization's name the record writes again (step 17).
    pub civilization_name: &'a [u8],
}

/// What a player's record takes from this machine's interface, which the app keeps
/// (`notes/players.md` 14): the chat recipients (`+0xb2c`, step 11's flags) and type
/// (`+0x9e0`), the selected group and the twenty saved groups (steps 13 and 16, `EEGroup::Save`
/// 005f6fea, `crate::formation_objects` keeps their formations), and the purchase window's two
/// flags (`+0xb45`, `+0xb46`).
#[derive(Clone, Copy, Debug)]
pub struct Presentation<'a> {
    pub chat_recipients: [u8; fields::STANCES],
    pub chat_type: u32,
    pub selected_units: List<'a, u32>,
    pub saved_units: [List<'a, u32>; fields::SAVED_GROUPS],
    /// Whether its civilization builder was open (`+0xb45`) and its purchase is done with
    /// (`+0xb46`).
    pub purchase_window: [u8; 2],
}

impl Presentation<'_> {
    /// A player's as `EEPlayer::InitializeState_00557182` leaves them: every recipient ticked,
    /// chat type 0, no units selected or saved, the window's flags clear.
    pub const INITIAL: Presentation<'static> = Presentation {
        chat_recipients: [1; fields::STANCES],
        chat_type: 0,
        selected_units: List::EMPTY,
        saved_units: [List::EMPTY; fields::SAVED_GROUPS],
        purchase_window: [0; 2],
    };
}

impl World<'_> {
    /// Player `slot`'s whole record (`EEPlayer::Save` 0055aaa8) from the world, with what the
    /// set-up gave it (`identity`) and this machine's interface (`shown`), its units' part given
    /// (`units`: the unit count and the buckets of the players chunk, `RTSPlayer::Save`), its
    /// lists made in `room`.
    pub fn player_record<'a>(
        &self,
        slot: u8,
        (identity, shown): (Identity<'a>, &Presentation<'a>),
        units: &fields::Roster<'a>,
        room: &'a mut [u8],
    ) -> Result<PlayerBody<'a>, Error> {
        let player = self.player(slot).ok_or(Error::Malformed)?;
        let mut pieces = Pieces { rest: room };
        let mut body = PlayerBody::blank();
        let (out, result) = (self.out(slot), u32::from(self.result_of(slot)));
        body.roster = fields::Roster {
            flag_466: u8::from(self.sight_on(slot)),
            flag_465: u8::from(self.sees_all(slot)),
            next_serial: self.serials[usize::from(slot)] & 0x00ff_ffff,
            number: u32::from(slot),
            color: identity.color,
            name: identity.name,
            unit_count: units.unit_count,
            buckets: units.buckets,
            flag_467: u8::from(out),
        };
        body.words_a44 =
            self.variables[usize::from(slot)].map(|w| u32::from_ne_bytes(w.to_ne_bytes()));
        body.upgrades = self.upgrade_records(slot, &mut pieces)?;
        body.tree = self.saved_tech_tree(slot, &mut pieces)?;
        body.goal_counter = self.goal_counter();
        body.word_b0c = self.gained_tally(slot);
        body.stockpile = pieces.gather(player.stockpile.into_iter())?;
        body.statistics = self.statistics_from_world(slot, identity.name, &mut pieces)?;
        let population = u32::from_ne_bytes(self.population_added(slot).to_ne_bytes());
        body.words_b10 = [population, self.keepers_of(slot)];
        // A slot past the game's players keeps `EEPlayer::InitializeState`'s war (00557182: every
        // other slot), which nothing changes while no player is there.
        for (other, stance) in (0u8..).zip(body.diplomacy.iter_mut()) {
            let war = if other < self.player_count() { self.at_war(slot, other) } else { true };
            stance.stance = u32::from(war);
            stance.flag = shown.chat_recipients[usize::from(other)];
        }
        body.air_traffic = self.saved_air_traffic(slot, &mut pieces)?;
        self.groups_from_world(slot, shown, &mut body);
        (body.word_a28, body.word_a2c) =
            (u32::from(self.war_state(slot)), self.citizen_producers(slot));
        (body.shared_sight, body.word_9e0) = (u8::from(player.shared_sight), shown.chat_type);
        body.civilization = self.civilization_saved(slot, &mut pieces)?;
        body.civilization_name = identity.civilization_name;
        body.improvements = self.saved_upgrade_queues(slot, &List::EMPTY, &mut pieces)?;
        body.list_19 = pieces.gather(self.repair_sites(slot))?;
        body.objectives = self.saved_herds(slot, &List::EMPTY, &mut pieces)?;
        body.table = self.saved_tributes(slot, &mut pieces)?;
        body.word_a30 = result;
        body.events = self.saved_events(slot, &List::EMPTY, &mut pieces)?;
        self.step_24(slot, shown, &mut body);
        body.list_26 = pieces.gather(self.listed_wonders(slot))?;
        assert_eq!(body.roster.number, u32::from(slot), "the player's own number");
        assert_eq!(body.stockpile.count() as usize, crate::world::STOCKPILE_SLOTS, "every slot");
        Ok(body)
    }

    /// Steps 13 and 16: the selected group (its formation, its units, the saved group it came
    /// from, -1 for none, `EESelectedGroup::Save` 005f9583) and the twenty saved groups, their
    /// formations the world's and their units the interface's.
    fn groups_from_world<'a>(&self, slot: u8, shown: &Presentation<'a>, body: &mut PlayerBody<'a>) {
        let (formations, last) = self.group_formations(slot);
        (body.selected_word, body.selected_units, body.selected_tail) =
            (formations[0], shown.selected_units, last);
        for ((saved, formation), units) in
            body.saved_groups.iter_mut().zip(&formations[1..]).zip(shown.saved_units)
        {
            (saved.word, saved.units) = (*formation, units);
        }
        assert_eq!(formations.len(), fields::SAVED_GROUPS + 1, "the selection and twenty");
        assert!(usize::from(slot) < crate::world::PLAYER_COUNT_MAX, "a player slot");
    }

    /// Step 24: the elevation bonus (`+0xa3c`), the healing countdown (`+0xa40`), whether it left
    /// before it was beaten (`+0xb44`), the purchase window's flags and whether it bought
    /// (`+0xb47`).
    fn step_24(&self, slot: u8, shown: &Presentation<'_>, body: &mut PlayerBody<'_>) {
        let at = usize::from(slot);
        let left = i32::try_from(self.wonder_powers[at].heal_milliseconds).unwrap_or(0);
        body.floats = [self.elevation_bonus[at], whole(left)];
        let gone = self.out(slot) && self.result_of(slot) == 0;
        let [visited, closed] = shown.purchase_window;
        let bought = self.civilizations().bought(slot);
        body.bytes = [u8::from(gone), visited, closed, u8::from(bought)];
        assert!(body.floats[0].is_finite(), "a bonus");
        assert!(body.bytes.iter().all(|b| *b <= 1), "flags");
    }
}

impl World<'_> {
    /// Player `slot`'s count of the units that keep it in the game (`+0xb14`, `crate::keep_alive`).
    fn keepers_of(&self, slot: u8) -> u32 {
        let count = self.keepers()[usize::from(slot)];
        assert!(count <= i32::try_from(self.unit_count).unwrap_or(i32::MAX), "at most every unit");
        u32::try_from(count).unwrap_or(0)
    }

    /// Player `slot`'s upgrade records (steps 2 and 3, `EEPlayer::Save` 0055aaa8 and
    /// `FUN_0062769b`): one for each class the player holds a record of, its id, an empty name,
    /// the sixteen levels (1 and the levels bought) and the points they took (`+0x44`, each level
    /// weighed by `FUN_00626f9a`; `FUN_00627078` adds them only for a class with an upgrade).
    fn upgrade_records<'a>(
        &self,
        slot: u8,
        pieces: &mut Pieces<'a>,
    ) -> Result<Upgrades<'a>, Error> {
        let classes = self.rules.classes.len();
        let records = (0..classes).filter_map(|class| {
            let class = u16::try_from(class).ok()?;
            self.class(class).filter(|c| c.present)?;
            let kind = self.kind(slot, class);
            let levels = core::array::from_fn(|stat| i32::from(kind.bought[stat]) + 1);
            let upgraded = self.has_upgrade(slot, class);
            let zeroed = if upgraded { self.points_bought(slot, class) } else { 0 };
            Some(Upgrade { class_id: u32::from(class), name: &[], levels, zeroed })
        });
        let list = pieces.gather(records)?;
        assert!(list.count() as usize <= classes, "a record a class at most");
        assert!(usize::from(slot) < crate::world::PLAYER_COUNT_MAX, "a player slot");
        Ok(Upgrades { ignored: 16, upgrades: Run::of(list) })
    }

    /// Player `slot`'s civilization (step 15, `FUN_00521df2`): the codes bought, the points
    /// available (`+0x34`) and earned (`+0x38`), the two flags and the name.
    fn civilization_saved<'a>(
        &self,
        slot: u8,
        pieces: &mut Pieces<'a>,
    ) -> Result<fields::Civilization<'a>, Error> {
        let record = self.civilizations().record(slot);
        let powers = pieces.gather(record.powers().iter().map(|code| u32::from(*code)))?;
        let name = pieces.bytes(record.name())?;
        let words = |value: i32| u32::from_ne_bytes(value.to_ne_bytes());
        let civilization = fields::Civilization {
            powers,
            word_34: words(self.civilization_points(slot)),
            word_38: words(record.total),
            flags: [u8::from(record.points_untouched), u8::from(record.unchanged)],
            name,
        };
        assert_eq!(civilization.powers.count() as usize, record.powers().len(), "every code");
        assert!(civilization.name.len() == record.name().len(), "the whole name");
        Ok(civilization)
    }

    /// Player `slot`'s statistics (step 9, `EEPlayerStatistics::Save` 0055df33): its name, the
    /// word `+0x300`, and all 31 rows, each its highest value, whether it keeps its pairs (rows
    /// 12 to 16, as `Clear` 0055dde0 flags them) and its pairs: the epoch's as kept, another
    /// row's last value at the time it was reported. Rows 13 to 16 keep only how often they rose,
    /// so their pairs are made up at their last report's time **[port]**.
    fn statistics_from_world<'a>(
        &self,
        slot: u8,
        name: &'a [u8],
        pieces: &mut Pieces<'a>,
    ) -> Result<Saved<'a>, Error> {
        let held = &self.player(slot).ok_or(Error::Malformed)?.statistics;
        let blank = StatisticsRow { word: 0, flag: 0, pairs: List::EMPTY };
        let mut rows = [blank; STATISTIC_COUNT];
        for (id, row) in (0u8..).zip(rows.iter_mut()) {
            let at = usize::from(id);
            let flagged = (HISTORY_FIRST..=HISTORY_LAST).contains(&id);
            let stamp = held.reported[at];
            row.word = held.highest[at];
            row.flag = u8::from(flagged);
            row.pairs = if id == EPOCH {
                pieces.gather(held.epoch_history().iter().map(|p| [p.value, p.milliseconds]))?
            } else if flagged {
                pieces.gather(rising(held, id).map(|value| [value, stamp]))?
            } else {
                pieces.gather(core::iter::once([held.last(id), stamp]))?
            };
            assert!(says_the_same(held, id, row), "the row reads back as the world has it");
        }
        let rows: Rows<'a> = pieces.gather(rows.into_iter())?;
        assert_eq!(rows.count() as usize, STATISTIC_COUNT, "every row, as the original writes");
        Ok(Saved { name, word: 0, rows })
    }

    /// Player `slot`'s wonders (step 26, `+0x900`), as `RegisterGainedUnit` (0055542d) listed
    /// them: the finished wonders with a stamp, the earliest first.
    fn listed_wonders(&self, slot: u8) -> impl Iterator<Item = u32> + '_ {
        assert!(slot < 32, "a player's slot");
        let mut last: Option<(u32, u32)> = None;
        let listed = move |u: &&crate::units::Unit| u.alive && u.wonder_listed && u.owner == slot;
        core::iter::from_fn(move || {
            let next = self.units().iter().filter(listed).map(|u| (u.wonder_since, u.id));
            let next = next.filter(|key| last.is_none_or(|l| *key > l)).min()?;
            assert!(last.is_none_or(|l| next.0 >= l.0), "the earliest first");
            last = Some(next);
            Some(next.1)
        })
    }
}

/// A count of milliseconds as the file's floats hold it.
#[allow(clippy::cast_precision_loss, reason = "within an hour, far below 2^24")]
fn whole(milliseconds: i32) -> f32 {
    let value = milliseconds as f32;
    assert!(value.is_finite(), "a time");
    assert!((value < 0.0) == (milliseconds < 0), "its sign");
    value
}

/// Whether the `file`'s row `id` reads back as what the statistics `held` say of it.
fn says_the_same(held: &Statistics, id: u8, file: &StatisticsRow<'_>) -> bool {
    let mut read = Statistics::EMPTY;
    read.restore_row(id, file.word, file.pairs.iter());
    let row = usize::from(id);
    let values = (read.last[row], read.highest[row]) == (held.last[row], held.highest[row]);
    let rises =
        !(HISTORY_FIRST..=HISTORY_LAST).contains(&id) || read.increases(id) == held.increases(id);
    let epochs = id != EPOCH || read.epoch_history() == held.epoch_history();
    assert!(row < STATISTIC_COUNT, "a row of the statistics");
    assert!(read.last[row] <= read.highest[row], "as restored");
    values && rises && epochs
}

/// Values that rise as often as row `id` did and end on its latest, none above its highest.
fn rising(held: &Statistics, id: u8) -> impl Iterator<Item = u32> {
    let (last, top, rises) = (held.last(id), held.highest[usize::from(id)], held.increases(id));
    assert!(rises == 0 || top > 0, "a rise leaves something above 0");
    assert!(last <= top, "never above the highest");
    // Down to 0 and up to the highest for each rise, then down to the latest when it is lower:
    // from the cleared row's 0 the first value is no rise.
    let up = (0..rises).flat_map(move |_| [0, top]);
    up.chain((rises == 0 || last < top).then_some(last))
}

/// `herd`'s record over the one the `file` has for it, all but its members' ids.
fn herd_record<'a>(herd: &Herd, file: Objective<'a>) -> Objective<'a> {
    let kind = u32::from(herd.kind);
    let mut record = file;
    record.words = [kind, u32::from(herd.owner), herd.leader, herd.threat];
    record.rectangle = [herd.roam.0, herd.roam.1, herd.roam.2, herd.roam.3];
    (record.half_a, record.half_b) = (herd.id, herd.area);
    record.flag = u8::from(herd.breeds);
    let [_, word_c0, _, _, word_e4, _, word_d8] = file.words_b;
    let mode = u32::from(herd.mode);
    record.words_b = [kind, word_c0, mode, herd.birth_at, word_e4, herd.due, word_d8];
    record.signed = [herd.join_squared, i32::try_from(herd.size_maximum).unwrap_or(i32::MAX)];
    record.word = herd.stalk_at;
    record.points[0] = [herd.threat_tile.0, herd.threat_tile.1];
    (record.tail[0], record.tail[1]) = (herd.chase_until, herd.hunt_at);
    assert!(herd.member_count > 0, "a herd has members");
    assert_eq!(record.tail[2], file.tail[2], "the word nothing reads stays");
    record
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;
    use std::vec::Vec;

    /// Row 13's rises come back from the pairs made up for them, with the latest and highest
    /// values: none, one that stays, several that end lower, and some that end at nothing.
    #[test]
    fn made_up_pairs_rise_as_often() {
        let reports: [&[u32]; 5] = [&[], &[4], &[3, 2, 5, 1], &[1, 0], &[2, 2, 7, 7]];
        for values in reports {
            let mut held = Statistics::EMPTY;
            for value in values {
                held.report(HISTORY_FIRST + 1, *value, 100);
            }
            let pairs: Vec<[u32; 2]> = rising(&held, HISTORY_FIRST + 1).map(|v| [v, 9]).collect();
            let mut read = Statistics::EMPTY;
            let highest = held.highest[usize::from(HISTORY_FIRST + 1)];
            read.restore_row(HISTORY_FIRST + 1, highest, pairs.into_iter());
            // The made-up pairs carry no report times.
            read.reported = held.reported;
            assert_eq!(read, held, "{values:?}");
        }
    }
}
