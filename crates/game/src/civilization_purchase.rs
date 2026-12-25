//! The in-game civilization purchase (`EEMCivUpgradesPurchased`, 0x7f, `Execute` 004b538b;
//! `notes/network_messages.md` 8.3): in a network game a person may buy a civilization during
//! the first five minutes (`crate::civilization_timer`). The host answers the person's request
//! (0x7e) with this message, for everyone, and every peer runs it.
//!
//! **`Execute`**, for the player slot the message names (`+0x38`, not the sender): only while
//! `EEGameOptions::CanBuyCivilization` (00524ebb) is false (the scenario editor's test play, or
//! the options' `+0x409`, a scenario's game, `crate::scenario_game`) or the player has not
//! bought yet (`+0xb47`), it names the player's civilization record (`player+0x468`, `SetName` 00521eb4: the message's
//! wide string, or the resource string its id names), buys the codes in order with charging
//! (`EECivilization::AddUpgrades` 00521c9c, each through `Buy` 00521c4b: priced against the
//! powers the record holds, refused when the price is above the points available while points
//! limit the game, `DAT_00918c22`, the lobby's custom civilizations option; otherwise the price
//! comes off the points, the code is kept and its power applied to the player's classes there
//! and then; the first refusal ends the list), and sets `+0xb47`; for a player other than the
//! local one it also sets `+0xb46` and `+0xb45`, the purchase window's flags, which only the
//! interface reads. It makes no draw.
//!
//! **The port**: the world keeps each player's record (the codes bought, kept by
//! [`World::set_up_civilization`] at a game's setup) and the bought flags, both saved; the
//! points available are the world's civilization points (`World::civilization_points`, the
//! record's `+0x34`, which triggers add to). A message arrives as one
//! `Action::CivilizationPurchase` per [`CODES_PER_PART`] codes (one with none for an empty
//! list), first and last marked; the first makes the test, each part buys its codes while none
//! was refused, and the last sets the flag. The name is the interface's and is not kept
//! **[port]**; a list past `crate::civilization::POWERS_MAX` codes is cut there by the reader
//! **[port]**.

use crate::civilization::Category;
use crate::civilization_record::Record;
use crate::world::{PLAYER_COUNT_MAX, World};

/// The codes one action carries.
pub const CODES_PER_PART: usize = 16;
/// The parts a whole list takes at most.
pub const PARTS_MAX: usize = crate::civilization::POWERS_MAX.div_ceil(CODES_PER_PART);

const _: () = assert!(PARTS_MAX == 4, "sixty-four codes in four parts");
const _: () = assert!(PLAYER_COUNT_MAX <= 32, "a bit a player in a word");

/// Each player's civilization record and whether it has bought in play, with the game's rule.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Civilizations {
    records: [Record; PLAYER_COUNT_MAX],
    /// A bit per player that has bought (`EEPlayer+0xb47`).
    bought: u32,
    /// Points limit the purchase (`DAT_00918c22`, the lobby's custom civilizations option).
    points_limited: bool,
    /// The purchase in progress between a message's parts: its tick, its player, and whether
    /// none of its codes was refused. Never saved: a message's parts run in one tick, so one
    /// left from an earlier tick (a part lost) is ignored.
    buying: Option<(u32, u8, bool)>,
    /// The host's requests in progress and its answers (`crate::civilization_request`), never
    /// saved.
    pub(crate) requests: crate::civilization_request::Requests,
}

impl Default for Civilizations {
    fn default() -> Civilizations {
        let made = Civilizations {
            records: [Record::default(); PLAYER_COUNT_MAX],
            bought: 0,
            points_limited: false,
            buying: None,
            requests: crate::civilization_request::Requests::default(),
        };
        assert_eq!(made.bought, 0, "nobody has bought");
        assert!(made.records.iter().all(|r| r.powers().is_empty()), "no powers");
        made
    }
}

impl Civilizations {
    /// What decides later play (`crate::world::fields`) at tick `now`: the records, who has
    /// bought, the rule, and a purchase or request between its parts, which run in one tick:
    /// one left from an earlier tick is ignored.
    pub(crate) fn decides(&self, now: u32) -> impl core::fmt::Debug + PartialEq + '_ {
        let Civilizations { records, bought, points_limited, buying, requests } = self;
        let records = crate::digest::Each(records.iter().map(Record::decides));
        let buying = buying.filter(|(tick, _, _)| *tick == now);
        assert!(bought >> PLAYER_COUNT_MAX == 0, "a bit per slot");
        assert!(buying.is_none_or(|b| usize::from(b.1) < PLAYER_COUNT_MAX), "a player slot");
        (records, bought, points_limited, buying, requests.decides(now))
    }

    /// Player `player`'s record.
    pub fn record(&self, player: u8) -> &Record {
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player slot");
        let record = &self.records[usize::from(player)];
        assert!(record.powers().len() <= crate::civilization::POWERS_MAX, "a bounded list");
        record
    }

    /// Whether player `player` has bought in play (`+0xb47`).
    pub fn bought(&self, player: u8) -> bool {
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player slot");
        let bought = self.bought >> player & 1 == 1;
        assert!(self.bought >> PLAYER_COUNT_MAX == 0, "a bit per slot");
        bought
    }

    /// `AddPoints` (00521b3f) on player `player`'s record but for the points available, which
    /// the world counts (`World::civilization_points`): the points earned rise and are no longer
    /// untouched.
    pub(crate) fn add_earned(&mut self, player: u8, points: u32) {
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player slot");
        let record = &mut self.records[usize::from(player)];
        record.total = record.total.wrapping_add(i32::from_ne_bytes(points.to_ne_bytes()));
        record.points_untouched = false;
        assert!(!record.points_untouched, "touched");
    }

    /// Sets both of player `player`'s counters (`SetPoints` 00521ea7), its flags as they were.
    pub(crate) fn set_points(&mut self, player: u8, points: i32) {
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player slot");
        let record = &mut self.records[usize::from(player)];
        let untouched = record.points_untouched;
        record.set_points(points);
        assert_eq!(record.points_untouched, untouched, "the flags kept");
    }

    /// Player `player` keeps `record` (the port's own save, `crate::save`).
    pub(crate) fn keep(&mut self, player: u8, record: &Record) {
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player slot");
        self.records[usize::from(player)] = *record;
        assert_eq!(self.record(player).name(), record.name(), "kept");
    }

    /// Player `player`'s bought flag as a saved game holds it (`+0xb47`, `EEPlayer::Load` step
    /// 24): set, a purchase in play is refused (`EEMCivUpgradesPurchased::Execute` 004b538b).
    pub(crate) fn restore_bought(&mut self, player: u8, bought: bool) {
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player slot");
        let bit = 1u32 << player;
        self.bought = if bought { self.bought | bit } else { self.bought & !bit };
        assert_eq!(self.bought(player), bought, "as saved");
    }

    /// Whether points limit the purchase (`DAT_00918c22`).
    pub fn points_limited(&self) -> bool {
        self.points_limited
    }

    /// The saved state: the bought bits, then each player's codes.
    pub(crate) fn saved(&self) -> (u32, [&[u16]; PLAYER_COUNT_MAX]) {
        let codes = core::array::from_fn(|at| self.records[at].powers());
        assert!(self.bought >> PLAYER_COUNT_MAX == 0, "a bit per slot");
        assert!(codes.iter().all(|c| c.len() <= crate::civilization::POWERS_MAX), "bounded");
        (self.bought, codes)
    }

    /// The state as saved: the bought bits and each player's codes, kept as the setup keeps
    /// them (`Record::premade` without the categories' prices, which only a later purchase
    /// reads again from the codes). None for a bit past the slots.
    pub(crate) fn restored(&self, bought: u32, codes: &[&[u16]]) -> Option<Civilizations> {
        if bought >> PLAYER_COUNT_MAX != 0 || codes.len() != PLAYER_COUNT_MAX {
            return None;
        }
        let requests = crate::civilization_request::Requests::default();
        let mut restored = Civilizations { bought, buying: None, requests, ..*self };
        for (record, kept) in restored.records.iter_mut().zip(codes) {
            *record = Record::premade(&[], record.name(), kept);
        }
        assert!(restored.buying.is_none(), "nothing in progress");
        assert_eq!(restored.bought, bought, "the bits as saved");
        Some(restored)
    }
}

impl<'a> World<'a> {
    /// The civilization categories (`dbcivilization`) the purchase prices and applies powers
    /// with, and whether points limit it (the lobby's custom civilizations option,
    /// `DAT_00918c22`). Without categories every code is free and applies nothing.
    pub fn set_civilization_rules(&mut self, categories: &'a [Category], limited: bool) {
        self.civilization_categories = categories;
        self.civilizations.points_limited = limited;
        assert_eq!(self.civilizations.points_limited, limited, "as set");
        assert!(categories.len() <= crate::civilization::CATEGORIES_MAX, "35 at most");
    }

    /// Each player's civilization record and the purchase's flags.
    pub fn civilizations(&self) -> &Civilizations {
        &self.civilizations
    }

    /// Player `player` keeps `record` as its civilization (`EEPlayer+0x468`).
    pub(crate) fn keep_civilization(&mut self, player: u8, record: &Record) {
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player slot");
        self.civilizations.records[usize::from(player)] = *record;
        assert_eq!(self.civilizations.record(player).powers(), record.powers(), "kept");
    }

    /// Player `player` keeps `record` as its civilization with the points it has available, and
    /// nothing is applied again: the record a saved game held (`Record::restored`, the record
    /// `EEPlayer::Load` reads at step 15) in place of the one its setup made from the same codes,
    /// or the nation a computer player picks, whose powers it has just applied (`FUN_00668465`).
    pub fn keep_loaded_civilization(&mut self, player: u8, record: &Record) {
        assert!(record.deferred().is_empty(), "a loaded record waits for nothing");
        self.keep_civilization(player, record);
        self.civilization_points[usize::from(player)] = record.available;
    }

    /// One part of `EEMCivUpgradesPurchased::Execute` (004b538b) for player `player`: its
    /// `codes`, `first` and `last` of the message's parts (see the module's documentation).
    pub(crate) fn civilization_purchase(
        &mut self,
        player: u8,
        codes: &[u16],
        (first, last): (bool, bool),
    ) {
        assert!(codes.len() <= CODES_PER_PART, "a part's codes");
        if self.player(player).is_none() {
            return;
        }
        let (slot, tick) = (usize::from(player), self.tick());
        if first {
            let buys = !self.can_buy_civilization() || !self.civilizations.bought(player);
            self.civilizations.buying = buys.then_some((tick, player, true));
            if buys {
                // `SetName` (00521eb4) marks the record changed; the name is not kept.
                self.civilizations.records[slot].unchanged = false;
            }
        }
        let current = |b: &(u32, u8, bool)| (b.0, b.1) == (tick, player);
        let Some((_, buyer, going)) = self.civilizations.buying.filter(current) else {
            return;
        };
        if going && !codes.is_empty() {
            let mut record = self.civilizations.records[slot];
            record.available = self.civilization_points[slot];
            let categories = self.civilization_categories;
            let charging = (true, self.civilizations.points_limited);
            let bought = self.buy_powers((&mut record, player), categories, codes, charging);
            self.civilization_points[slot] = record.available;
            self.civilizations.records[slot] = record;
            self.civilizations.buying = Some((tick, buyer, bought == codes.len()));
        }
        if last {
            self.civilizations.bought |= 1 << player;
            self.civilizations.buying = None;
        }
        assert!(!last || self.civilizations.bought(player), "bought once the list is done");
        assert!(last || self.civilizations.buying.is_some(), "a purchase in progress");
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use crate::command::{Action, Command};
    use crate::world::tests::Fixture;

    /// Category 0: slot 21 (the population share, 0.25) costs 10 points and slot 2 costs 12;
    /// each pick already made in it adds 3.
    fn categories() -> [Category; 1] {
        let mut category =
            Category { unit_set: 1, cost_increase_per_pick: 3, ..Category::default() };
        (category.values[20], category.costs[20]) = (0.25, 0.1);
        category.costs[1] = 0.125;
        [category]
    }

    /// One part of a purchase for `player`, as the reader makes it.
    fn part(world: &mut World<'_>, player: u8, list: &[u16], (first, last): (bool, bool)) {
        let mut codes = [0u16; CODES_PER_PART];
        codes[..list.len()].copy_from_slice(list);
        let count = u8::try_from(list.len()).unwrap();
        let action = Action::CivilizationPurchase { player, codes, count, first, last };
        world.apply(Command { tick: world.tick(), player: 2, sequence: 0, action });
    }

    /// `EEMCivUpgradesPurchased::Execute` (004b538b): the named player (not the sender) buys
    /// the population share, which raises its cap at once (10, the limit of 20 shared by two
    /// players, to 13), and is marked bought; a second
    /// purchase is ignored, and the bought codes survive a save.
    #[test]
    fn a_purchase_applies_its_powers_once() {
        let categories = categories();
        let mut fixture = Fixture::new();
        fixture.players = 3;
        let mut world = fixture.world(5);
        world.set_civilization_rules(&categories, false);
        world.set_population_limit(20);
        let share = crate::civilization_record::pack(0, 21);
        assert_eq!(world.population_cap(1), Some(10), "the limit shared by two players");
        part(&mut world, 1, &[share], (true, true));
        assert_eq!(world.population_cap(1), Some(13), "the share applied: 12.5, rounded");
        assert_eq!(world.population_cap(2), Some(10), "the sender's own untouched");
        assert!(world.civilizations().bought(1) && !world.civilizations().bought(2));
        assert_eq!(world.civilizations().record(1).powers(), [share], "kept");
        part(&mut world, 1, &[share], (true, true));
        assert_eq!(world.population_cap(1), Some(13), "bought once only");
        let mut bytes = std::vec![0u8; 1 << 20];
        let length = crate::save::save(&world, &mut bytes).unwrap() as usize;
        let mut other = Fixture::new();
        other.players = 3;
        let mut loaded = other.world(1);
        crate::save::load(&mut loaded, &bytes[..length]).unwrap();
        assert_eq!(loaded.civilizations().record(1).powers(), [share], "saved");
        assert!(loaded.civilizations().bought(1), "the flag saved");
    }

    /// With points limiting the purchase and 25 points, slot 2 costs 12, a second pick in its
    /// category 15 (refused, 13 left), and the refusal ends the list: the share after it in the
    /// next part is not bought either. The points left are the world's civilization points.
    #[test]
    fn a_refused_code_ends_the_purchase() {
        let categories = categories();
        let mut fixture = Fixture::new();
        fixture.players = 3;
        let mut world = fixture.world(5);
        world.set_civilization_rules(&categories, true);
        world.set_population_limit(20);
        world.add_civilization_points(1, 25);
        let (slot_two, share) =
            (crate::civilization_record::pack(0, 2), crate::civilization_record::pack(0, 21));
        part(&mut world, 1, &[slot_two, slot_two], (true, false));
        part(&mut world, 1, &[share], (false, true));
        assert_eq!(world.civilizations().record(1).powers(), [slot_two], "one bought");
        assert_eq!(world.civilization_points(1), 13, "12 spent");
        assert_eq!(world.population_cap(1), Some(10), "the share never reached");
        assert!(world.civilizations().bought(1), "marked bought all the same");
    }
}
