//! A player's civilization as the game holds it (`EECivilization`, `notes/economy.md` 6.3):
//! the powers it bought, its points, and the civilization builder's rules for pricing and
//! buying powers, with the manager's helpers that price and list them
//! (`EECivilizationManager`).
//!
//! A power is a 16-bit code, `category << 6 | slot` (`crate::civilization::Power`). Picking one
//! costs its slot's base cost times 100, rounded, plus the category's cost per pick for each
//! power already picked in the same category. Buying charges that cost against the points
//! available, keeps the code and applies the power to the player's classes. The population
//! share (slot 21) waits: a game's setup applies every other power first and the share only
//! once the population limit and the players are known (`Reapply`, `ApplyDeferred`).

use crate::civilization::{CATEGORIES_MAX, Category, POWERS_MAX, Power, SLOTS};
use crate::scalar::X87;

/// The bytes of a civilization's name a record keeps.
pub const NAME_BYTES_MAX: usize = 256;
/// What `Reapply` (00521d1a) and `ApplyDeferred` (00521da5) return when a power names no
/// category the manager holds.
pub const NOT_APPLIED: u32 = 13;
/// The slot whose power waits for the population limit (`0x15`).
const POPULATION_SLOT: u32 = 21;
/// Every power the manager can list: 35 categories of 37 slots (`GetUpgrades` 00669a90).
pub const UPGRADES_MAX: usize = CATEGORIES_MAX * SLOTS as usize;
/// Categories a code's ten bits can name, for counting picks per category.
const CODE_CATEGORIES: usize = 1 << 10;
/// [`CATEGORIES_MAX`] as the manager's walks count it.
const CATEGORY_COUNT: u32 = 35;
const _: () = assert!(UPGRADES_MAX == 1295, "35 × 37");
const _: () = assert!(CATEGORIES_MAX == CATEGORY_COUNT as usize, "one count");
const _: () = assert!(SLOTS == 37, "slots 1 to 37");
const _: () = assert!(CATEGORIES_MAX <= CODE_CATEGORIES, "a category fits in a code");

/// The original's unsigned view of an `int`.
fn unsigned(value: i32) -> u32 {
    let word = u32::from_ne_bytes(value.to_ne_bytes());
    assert_eq!(word.to_ne_bytes(), value.to_ne_bytes(), "the same bits");
    word
}

/// The code of `slot` in `category` (`FUN_00669a55`): `(slot & 0x3f) + category × 0x40`, kept
/// as the original keeps codes, in 16 bits.
#[allow(clippy::cast_possible_truncation, reason = "codes are 16-bit words")]
pub fn pack(category: u32, slot: u32) -> u16 {
    let code = (slot & 0x3f).wrapping_add(category.wrapping_mul(0x40)) as u16;
    assert_eq!(u32::from(code) & 0x3f, slot & 0x3f, "the slot in the low six bits");
    assert!(category >= 1024 || Power::of(u32::from(code)).category == category);
    code
}

/// A slot's value and base cost (`GetCategoryLevel` 006699f0, through `TryGetAttributeRecord`
/// 00669a32): `None` when the category is not one the manager holds. `categories` must be the
/// categories read, no more, as the manager's count at `+0x3904` bounds them. A slot outside
/// 1 to 37 reads neighbouring words in the original; the port answers `None` **[port]**, and
/// no list the game offers holds one (`ForEachAttributeLevel` walks 1 to 37).
pub fn level(categories: &[Category], category: u32, slot: u32) -> Option<(f32, f32)> {
    let record = categories.get(crate::map::index(category))?;
    let at = slot.checked_sub(1).filter(|s| *s < SLOTS)?;
    let found = (record.values[crate::map::index(at)], record.costs[crate::map::index(at)]);
    assert!(crate::map::index(category) < categories.len(), "a held category");
    assert!((1..=SLOTS).contains(&slot), "a slot of the record");
    Some(found)
}

/// [`level`] for a code (`FUN_006699d1`).
pub fn level_of(categories: &[Category], code: u16) -> Option<(f32, f32)> {
    let power = Power::of(u32::from(code));
    assert!(power.category < 1024 && power.slot < 64, "a 16-bit code");
    level(categories, power.category, power.slot)
}

/// The points each power already picked in the code's category adds (`FUN_0066952c`, the
/// record's `+0x70`). The original reads it without a bound; the port gives 0 past the
/// categories held **[port]**.
pub fn cost_increase(categories: &[Category], code: u16) -> i32 {
    let category = Power::of(u32::from(code)).category;
    let increase =
        categories.get(crate::map::index(category)).map_or(0, |c| c.cost_increase_per_pick);
    assert!(category < 1024, "ten bits");
    assert!(increase == 0 || crate::map::index(category) < categories.len(), "held");
    increase
}

/// How many codes of `picked` share `code`'s category (`CountInCategory` 00669557).
pub fn count_in_category(code: u16, picked: &[u16]) -> i32 {
    let category = Power::of(u32::from(code)).category;
    let count = picked.iter().filter(|p| Power::of(u32::from(**p)).category == category).count();
    assert!(count <= picked.len(), "a count of the list");
    i32::try_from(count).expect("lists are short")
}

/// A pick's base cost (`FUN_00521acb`): the slot's base cost times 100 (`DAT_00825238`) on
/// the x87, stored as an `f32` (00521af6) and rounded by `fistp` (ties to even); 0 when the code names no held category.
pub fn base_cost(categories: &[Category], code: u16) -> i32 {
    let Some((_, cost)) = level_of(categories, code) else { return 0 };
    let points = X87::load((X87::load(cost) * 100.0f32).store()).round();
    assert!(cost.is_finite(), "costs are numbers");
    assert!(points != i32::MIN || cost.abs() > 2.0e7, "in range for a finite cost");
    points
}

/// The cost of picking `code` with `already` powers picked in its category (`FUN_005219e8`:
/// `increase × already + base`, in the original's wrapping `int`).
pub fn point_cost(categories: &[Category], code: u16, already: i32) -> i32 {
    let increase = cost_increase(categories, code);
    let cost = increase.wrapping_mul(already).wrapping_add(base_cost(categories, code));
    assert!(already >= 0, "a count");
    assert!(increase != 0 || cost == base_cost(categories, code), "no increase adds nothing");
    cost
}

/// Visits slots 1 to 37 of `category` with each one's code, category and slot, while `visit`
/// says to go on (`ForEachAttributeLevel` 0066998e). Returns the last answer: true only when
/// every slot was visited and the last said go on; false at once for a category past 34.
pub fn for_each_level(category: u32, visit: &mut impl FnMut(u16, u32, u32) -> bool) -> bool {
    if category >= CATEGORY_COUNT {
        return false;
    }
    let mut going = true;
    for slot in 1..=SLOTS {
        going = visit(pack(category, slot), category, slot);
        if !going {
            break;
        }
    }
    assert!(category < CATEGORY_COUNT, "a category of the manager");
    assert!(!going || category < CATEGORY_COUNT, "only a held category goes on");
    going
}

/// Visits every category's levels in order, stopping when `visit` says stop
/// (`ForEachUpgrade` 0066996b).
pub fn for_each_upgrade(visit: &mut impl FnMut(u16, u32, u32) -> bool) {
    let mut categories = 0u32;
    for category in 0..CATEGORY_COUNT {
        categories += 1;
        if !for_each_level(category, visit) {
            break;
        }
    }
    assert!(categories >= 1, "the first category is always walked");
    assert!(categories <= CATEGORY_COUNT, "35 at most");
}

/// Every power's code, category by category and slot by slot, into `out` (`GetUpgrades`
/// 00669a90, whose functor `EECMGetUpgrades` collects each code and goes on). Returns how
/// many were written: all 1295 when `out` has room.
pub fn upgrades(out: &mut [u16]) -> usize {
    let mut written = 0usize;
    for_each_upgrade(&mut |code, _, _| {
        if let Some(slot) = out.get_mut(written) {
            *slot = code;
            written += 1;
        }
        true
    });
    assert!(written <= out.len(), "within the buffer");
    assert!(written == UPGRADES_MAX || written == out.len(), "all, or as many as fit");
    written
}

/// A player's civilization (`EECivilization`): the codes bought (`+4`), the population codes
/// waiting (`+0x10`), the points available (`+0x34`) and earned (`+0x38`), two flags and the
/// name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Record {
    powers: [u16; POWERS_MAX],
    power_count: u8,
    deferred: [u16; POWERS_MAX],
    deferred_count: u8,
    /// Points left to spend (`+0x34`), compared unsigned with a pick's cost.
    pub available: i32,
    /// Points earned in all (`+0x38`).
    pub total: i32,
    /// No points have been added since it was made (`+0x3c`).
    pub points_untouched: bool,
    /// Nothing has been bought and the name not set since it was made (`+0x3d`).
    pub unchanged: bool,
    name: [u8; NAME_BYTES_MAX],
    name_length: u16,
}

impl Default for Record {
    /// A new civilization (`FUN_0052198c`): no powers, no points, both flags set.
    fn default() -> Record {
        let made = Record {
            powers: [0; POWERS_MAX],
            power_count: 0,
            deferred: [0; POWERS_MAX],
            deferred_count: 0,
            available: 0,
            total: 0,
            points_untouched: true,
            unchanged: true,
            name: [0; NAME_BYTES_MAX],
            name_length: 0,
        };
        assert!(made.points_untouched && made.unchanged, "both flags start set");
        assert!(made.powers().is_empty() && made.deferred().is_empty(), "nothing bought");
        made
    }
}

impl Record {
    /// What decides later play (`crate::world::fields`): the codes, up to their counts. The
    /// name, the points and the flags are the civilization builder's: the purchase takes the
    /// points from the player (`World::civilization_points`) before it reads them here, and a
    /// save, which does not keep them, loses nothing a rule reads.
    pub(crate) fn decides(&self) -> impl core::fmt::Debug + PartialEq + '_ {
        let Record {
            powers: _,
            power_count,
            deferred: _,
            deferred_count,
            available: _,
            total: _,
            points_untouched: _,
            unchanged: _,
            name: _,
            name_length: _,
        } = self;
        let codes = (self.powers(), self.deferred());
        assert_eq!(codes.0.len(), usize::from(*power_count), "every code");
        assert_eq!(codes.1.len(), usize::from(*deferred_count), "every code waiting");
        codes
    }

    /// The codes bought, in order.
    pub fn powers(&self) -> &[u16] {
        assert!(usize::from(self.power_count) <= POWERS_MAX, "a bounded list");
        &self.powers[..usize::from(self.power_count)]
    }

    /// The population codes waiting for [`Record::apply_deferred`].
    pub fn deferred(&self) -> &[u16] {
        assert!(usize::from(self.deferred_count) <= POWERS_MAX, "a bounded list");
        &self.deferred[..usize::from(self.deferred_count)]
    }

    pub fn name(&self) -> &[u8] {
        assert!(usize::from(self.name_length) <= NAME_BYTES_MAX, "a bounded name");
        &self.name[..usize::from(self.name_length)]
    }

    /// Whether `code` can be picked, and its cost (`CanAfford` 005219f8): the cost counts the
    /// powers of `picked` in its category, or this civilization's own when `picked` is `None`,
    /// and is affordable when it is at most the points available, compared unsigned, or when
    /// points do not limit the game (`DAT_00918c22` clear).
    pub fn can_afford(
        &self,
        categories: &[Category],
        code: u16,
        picked: Option<&[u16]>,
        points_limited: bool,
    ) -> (bool, i32) {
        let already = count_in_category(code, picked.unwrap_or(self.powers()));
        let cost = point_cost(categories, code, already);
        let within = unsigned(cost) <= unsigned(self.available);
        let affordable = within || !points_limited;
        assert!(already >= 0, "a count");
        assert!(points_limited || affordable, "free when points do not limit");
        (affordable, cost)
    }

    /// Whether every code of `list` can be picked (`CanAffordAll` 00521a57): each is priced
    /// against the codes of the list before it, not this civilization's, and checked alone
    /// against the points available, which nothing is taken from; the first that cannot ends
    /// it. An empty list is affordable.
    pub fn can_afford_all(
        &self,
        categories: &[Category],
        list: &[u16],
        points_limited: bool,
    ) -> bool {
        let mut counts = [0i32; CODE_CATEGORIES];
        let mut checked = 0usize;
        for code in list {
            let category = crate::map::index(Power::of(u32::from(*code)).category);
            let cost = point_cost(categories, *code, counts[category]);
            let within = unsigned(cost) <= unsigned(self.available);
            if !within && points_limited {
                return false;
            }
            counts[category] += 1;
            checked += 1;
        }
        assert_eq!(checked, list.len(), "every code checked");
        assert!(counts.iter().all(|c| *c >= 0), "counts");
        true
    }

    /// Points a trigger or the setup gives (`AddPoints` 00521b3f): both counters rise, and the
    /// points are no longer untouched.
    pub fn add_points(&mut self, points: i32) {
        let before = self.available;
        self.available = self.available.wrapping_add(points);
        self.total = self.total.wrapping_add(points);
        self.points_untouched = false;
        assert_eq!(self.available.wrapping_sub(before), points, "added");
        assert!(!self.points_untouched, "touched");
    }

    /// Sets the points available alone (`SetAvailablePoints` 00521e9d).
    pub fn set_available(&mut self, points: i32) {
        self.available = points;
        assert_eq!(self.available, points);
    }

    /// Sets both counters to `points` (`SetPoints` 00521ea7).
    pub fn set_points(&mut self, points: i32) {
        self.total = points;
        self.available = points;
        assert_eq!(self.available, self.total, "both counters");
    }

    /// Names the civilization (`SetName` 00521eb4), which marks it changed. A name past
    /// [`NAME_BYTES_MAX`] is cut there **[port]**.
    pub fn set_name(&mut self, name: &[u8]) {
        let length = name.len().min(NAME_BYTES_MAX);
        self.name[..length].copy_from_slice(&name[..length]);
        self.name_length = u16::try_from(length).expect("bounded");
        self.unchanged = false;
        assert_eq!(self.name().len(), length, "the name as given");
        assert!(!self.unchanged, "changed");
    }

    /// The record as `FUN_00521b50` loads it from a saved game: its codes, the points available
    /// (`+0x34`) and earned (`+0x38`), the two flags (`+0x3c`, `+0x3d`) and the name, nothing
    /// applied (the game's setup applies the codes, `Reapply` 00521d1a). Codes past
    /// [`POWERS_MAX`] and a name past [`NAME_BYTES_MAX`] are cut there **[port]**.
    pub fn restored(
        codes: impl Iterator<Item = u16>,
        (available, total): (i32, i32),
        (points_untouched, unchanged): (bool, bool),
        name: &[u8],
    ) -> Record {
        let mut record = Record::default();
        for code in codes {
            Record::keep(&mut record.powers, &mut record.power_count, code);
        }
        let length = name.len().min(NAME_BYTES_MAX);
        record.name[..length].copy_from_slice(&name[..length]);
        record.name_length = u16::try_from(length).expect("bounded");
        (record.available, record.total) = (available, total);
        (record.points_untouched, record.unchanged) = (points_untouched, unchanged);
        assert!(record.deferred().is_empty(), "nothing waits");
        assert_eq!(record.name().len(), length, "the name as saved");
        record
    }

    /// A premade civilization as the game loads it into a player's record (`FUN_00668465`):
    /// both counters set to 0 and the name set; then for each code, its price against the codes
    /// kept so far (`CanAfford`), both counters set to the points earned plus that price
    /// (`SetPoints`, from `+0x38`: the getter 004a9a9e is `mov eax, [ecx+0x38]`), and the code
    /// bought with charging, which takes the price back from the points available; last, the
    /// points available set to 0. So the record keeps every code and has earned their total price. The original's `Buy` also
    /// applies each power to the player's classes then, which its game setup builds afresh and
    /// applies again (`Reapply`); the port applies them once, at setup
    /// ([`World::set_up_civilization`]).
    pub fn premade(categories: &[Category], name: &[u8], codes: &[u16]) -> Record {
        let mut record = Record::default();
        record.set_points(0);
        record.set_name(name);
        for code in codes.iter().take(POWERS_MAX) {
            let (_, cost) = record.can_afford(categories, *code, None, true);
            record.set_points(record.total.wrapping_add(cost));
            let (affordable, cost) = record.can_afford(categories, *code, None, true);
            if affordable {
                record.available = record.available.wrapping_sub(cost);
                Record::keep(&mut record.powers, &mut record.power_count, *code);
            }
            record.unchanged = false;
        }
        record.set_available(0);
        assert_eq!(record.available, 0, "nothing left to spend");
        assert!(record.powers().len() <= codes.len(), "at most the codes given");
        record
    }

    fn keep(list: &mut [u16; POWERS_MAX], count: &mut u8, code: u16) {
        // The original's vectors grow; a list past POWERS_MAX drops the code [port].
        if let Some(slot) = list.get_mut(usize::from(*count)) {
            *slot = code;
            *count += 1;
        }
        assert!(usize::from(*count) <= POWERS_MAX, "a bounded list");
    }
}

impl crate::world::World<'_> {
    /// Applies one power to `player`'s classes (`EECivilizationManager` 00669ade): false, and
    /// nothing changed, when its code names no category held; otherwise its slot's value is
    /// applied as [`crate::world::World::apply_civilization`] does it, and true.
    pub fn apply_power(&mut self, player: u8, categories: &[Category], code: u16) -> bool {
        if level_of(categories, code).is_none() {
            return false;
        }
        let power = Power::of(u32::from(code));
        self.apply_civilization(player, core::iter::once(power), categories);
        assert!(crate::map::index(power.category) < categories.len(), "a held category");
        assert!(usize::from(player) < crate::world::PLAYER_COUNT_MAX, "a player slot");
        true
    }

    /// Buys `code` for `player` (`Buy` 00521c4b). When `charge` is set, a code it cannot
    /// afford is refused (false) and otherwise its cost is taken from the points available
    /// and the code kept; without `charge` the code is applied but not kept. Either way the
    /// power is applied, whether or not its category is held, and the civilization marked
    /// changed.
    pub fn buy_power(
        &mut self,
        (record, player): (&mut Record, u8),
        categories: &[Category],
        code: u16,
        (charge, points_limited): (bool, bool),
    ) -> bool {
        if charge {
            let (affordable, cost) = record.can_afford(categories, code, None, points_limited);
            if !affordable {
                return false;
            }
            record.available = record.available.wrapping_sub(cost);
            Record::keep(&mut record.powers, &mut record.power_count, code);
        }
        self.apply_power(player, categories, code);
        record.unchanged = false;
        assert!(!record.unchanged, "changed");
        assert!(!charge || record.powers().contains(&code) || record.powers().len() == POWERS_MAX);
        true
    }

    /// Buys each code of `list` in order until one is refused (`AddUpgrades` 00521c9c).
    /// Returns how many were bought.
    pub fn buy_powers(
        &mut self,
        (record, player): (&mut Record, u8),
        categories: &[Category],
        list: &[u16],
        charging: (bool, bool),
    ) -> usize {
        let mut bought = 0usize;
        for code in list {
            if !self.buy_power((record, player), categories, *code, charging) {
                break;
            }
            bought += 1;
        }
        assert!(bought <= list.len(), "at most the list");
        assert!(charging.0 || bought == list.len(), "without charging nothing is refused");
        bought
    }

    /// Applies the civilization's powers to `player` at a game's setup (`Reapply` 00521d1a):
    /// each population code (slot 21) is set aside for [`World::apply_deferred_powers`], every
    /// other is applied; the first that names no held category stops it, and the answer is
    /// then [`NOT_APPLIED`], else 0.
    pub fn reapply_powers(
        &mut self,
        record: &mut Record,
        player: u8,
        categories: &[Category],
    ) -> u32 {
        let powers = *record;
        for code in powers.powers() {
            if Power::of(u32::from(*code)).slot == POPULATION_SLOT {
                Record::keep(&mut record.deferred, &mut record.deferred_count, *code);
            } else if !self.apply_power(player, categories, *code) {
                return NOT_APPLIED;
            }
        }
        assert!(record.deferred().len() <= POWERS_MAX, "a bounded list");
        assert_eq!(record.powers(), powers.powers(), "the powers stay as bought");
        0
    }

    /// Applies the population codes set aside to `player` once the game's limit and players
    /// are known (`ApplyDeferred` 00521da5, from `EEWorld::SetUpGame` 0052e7c8): the first
    /// that names no held category stops it with [`NOT_APPLIED`] and the list is kept;
    /// otherwise the list is emptied and the answer is 0.
    pub fn apply_deferred_powers(
        &mut self,
        record: &mut Record,
        player: u8,
        categories: &[Category],
    ) -> u32 {
        let deferred = *record;
        for code in deferred.deferred() {
            if !self.apply_power(player, categories, *code) {
                return NOT_APPLIED;
            }
        }
        record.deferred_count = 0;
        assert!(record.deferred().is_empty(), "applied and cleared");
        assert_eq!(record.powers(), deferred.powers(), "the powers stay as bought");
        0
    }

    /// A player's civilization at a game's setup, after its population limit is set: every
    /// power but the population shares (`Reapply` 00521d1a), then the shares
    /// (`ApplyDeferred` 00521da5, from `EEWorld::SetUpGame` 0052e7c8). Returns the first's
    /// answer if it stopped, else the second's: 0, or [`NOT_APPLIED`].
    pub fn set_up_civilization(
        &mut self,
        record: &mut Record,
        player: u8,
        categories: &[Category],
    ) -> u32 {
        let reapplied = self.reapply_powers(record, player, categories);
        if reapplied != 0 {
            self.keep_civilization(player, record);
            return reapplied;
        }
        let deferred = self.apply_deferred_powers(record, player, categories);
        // The player keeps its record (`EEPlayer+0x468`) for a purchase in play.
        self.keep_civilization(player, record);
        assert!(deferred == 0 || deferred == NOT_APPLIED, "one of two answers");
        assert!(deferred != 0 || record.deferred().is_empty(), "the shares applied");
        deferred
    }

    /// The population codes again after the game's limit changes (`FUN_00521cd2`, from
    /// `EEWorld::SetPopulationLimit` 005311af, which first zeroes each player's bonus): each
    /// population code of the civilization is applied to player 0, nature, not to the
    /// civilization's own player, as the original pushes 0 (00521d04) **[sure]**. So a limit
    /// changed after the setup (the scenario editor's settings) leaves the players without
    /// their population shares. Returns how many were applied.
    pub fn reapply_population_to_nature(
        &mut self,
        record: &Record,
        categories: &[Category],
    ) -> u32 {
        let mut applied = 0u32;
        for code in record.powers() {
            if Power::of(u32::from(*code)).slot == POPULATION_SLOT {
                applied += u32::from(self.apply_power(0, categories, *code));
            }
        }
        assert!(crate::map::index(applied) <= record.powers().len(), "at most the powers");
        assert!(applied == 0 || !categories.is_empty(), "applied from held categories");
        applied
    }

    /// `EEWorld::SetPopulationLimit` (005311af), the scenario editor's limit change: the limit
    /// stored (`FUN_0053ba3c`); then each player slot 1 to 16 that holds a player has its
    /// bonus `+0xb1c` zeroed and its civilization's population codes applied again, to nature
    /// (`FUN_00521cd2` on `player+0x468`, read from the disassembly at 005311cf); then the team
    /// bonus is applied (`ApplyTeamPopulationBonus_0052d3fe`). The techs' bonus `+0xb20` stays.
    /// `civilizations` pairs each slot with its record. Returns the codes applied.
    pub fn change_population_limit(
        &mut self,
        limit: u32,
        civilizations: &[(u8, &Record)],
        categories: &[Category],
    ) -> u32 {
        self.population_limit = limit;
        let applied = self.population_bonuses_again(civilizations, categories);
        assert_eq!(self.population_limit, limit, "stored");
        applied
    }

    /// `EEWorld::SetPlayerCount` (005311f1, from `LoadDefaultScenarioIntoWorld_0065f6cd`): the
    /// players in use set (`RTSWorld::SetPlayerCount` 0053ba28, whose even share and population
    /// counts the port derives as they are asked), then the bonus passes of
    /// [`World::change_population_limit`] with the new share. Returns the codes applied.
    pub fn change_player_count(
        &mut self,
        players: u32,
        civilizations: &[(u8, &Record)],
        categories: &[Category],
    ) -> u32 {
        self.set_players_in_use(players);
        let applied = self.population_bonuses_again(civilizations, categories);
        assert!(self.players_in_use >= 1, "the world's slot at least");
        applied
    }

    /// The passes `SetPopulationLimit` and `SetPlayerCount` share: each player slot 1 to 16
    /// holding a player has `+0xb1c` zeroed and its civilization's population codes applied
    /// again to nature (`FUN_00521cd2`), and then the team bonus is applied (`0052d3fe`).
    fn population_bonuses_again(
        &mut self,
        civilizations: &[(u8, &Record)],
        categories: &[Category],
    ) -> u32 {
        let mut applied = 0u32;
        for player in 1..crate::world::PLAYER_COUNT_MAX {
            let player = u8::try_from(player).expect("a player slot");
            if self.player(player).is_none() {
                continue;
            }
            self.population_bonus[usize::from(player)] = 0;
            for (_, record) in civilizations.iter().filter(|(slot, _)| *slot == player) {
                applied += self.reapply_population_to_nature(record, categories);
            }
        }
        self.apply_team_bonus(self.population_holders());
        assert!(applied == 0 || !categories.is_empty(), "applied from held categories");
        assert!(crate::map::index(applied) <= civilizations.len() * POWERS_MAX, "the codes held");
        applied
    }
}

#[cfg(test)]
mod tests {
    use super::{NOT_APPLIED, Record, UPGRADES_MAX, base_cost, pack, point_cost, upgrades};
    use crate::civilization::Category;

    /// Two categories: 0 with a cost per pick of 3, slot 2 costing 0.125 and slot 3 0.375
    /// (12.5 and 37.5 points, both exact, which `fistp` rounds to even: 12 and 38); 1 with
    /// none.
    fn categories() -> [Category; 2] {
        let mut first = Category { unit_set: 1, cost_increase_per_pick: 3, ..Category::default() };
        first.costs[1] = 0.125;
        first.costs[2] = 0.375;
        first.values[1] = 0.25;
        let second = Category { unit_set: 1, ..Category::default() };
        [first, second]
    }

    /// Costs are the slot's base cost times 100 rounded to even, plus the category's increase
    /// per pick already made; a code past the held categories costs nothing.
    #[test]
    fn picks_cost_their_base_and_the_categorys_increase() {
        let categories = categories();
        assert_eq!(base_cost(&categories, pack(0, 2)), 12, "12.5 rounds to even");
        assert_eq!(base_cost(&categories, pack(0, 3)), 38, "37.5 rounds to even");
        assert_eq!(point_cost(&categories, pack(0, 2), 2), 18, "3 × 2 + 12");
        assert_eq!(point_cost(&categories, pack(5, 2), 4), 0, "no such category");
        let mut close = categories;
        (close[0].costs[1], close[0].costs[2]) = (0.015, 0.025);
        assert_eq!(base_cost(&close, pack(0, 2)), 2, "1.5 once stored");
        assert_eq!(base_cost(&close, pack(0, 3)), 2, "2.5 once stored");
    }

    /// With 20 points a civilization holding one pick in category 0 prices slot 2 at 15
    /// (3 + 12): affordable; at 14 points not, unless points do not limit the game. A list of
    /// slot 2 twice is checked pick by pick against the list (12, then 15), never summed: 15
    /// points afford it, 14 do not.
    #[test]
    fn affording_compares_each_pick_with_the_points_left() {
        let categories = categories();
        let mut record = Record::default();
        record.set_points(20);
        record.powers[0] = pack(0, 3);
        record.power_count = 1;
        assert_eq!(record.can_afford(&categories, pack(0, 2), None, true), (true, 15));
        record.set_available(14);
        assert_eq!(record.can_afford(&categories, pack(0, 2), None, true), (false, 15));
        assert!(record.can_afford(&categories, pack(0, 2), None, false).0, "free play");
        record.set_available(15);
        assert!(record.can_afford_all(&categories, &[pack(0, 2), pack(0, 2)], true));
        record.set_available(14);
        assert!(!record.can_afford_all(&categories, &[pack(0, 2), pack(0, 2)], true));
        record.set_available(-1);
        assert!(record.can_afford_all(&categories, &[pack(0, 2)], true), "unsigned: huge");
    }

    /// Adding points raises both counters and clears the untouched flag; naming clears the
    /// unchanged flag.
    #[test]
    fn points_and_names_mark_the_record() {
        let mut record = Record::default();
        record.add_points(7);
        assert_eq!((record.available, record.total, record.points_untouched), (7, 7, false));
        assert!(record.unchanged);
        record.set_name(b"Franks");
        assert_eq!((record.name(), record.unchanged), (&b"Franks"[..], false));
    }

    /// Buying with a charge takes the cost and keeps the code, and a pick it cannot afford is
    /// refused and ends a list: from 30 points, 12, then 15 (one pick already), then 18 over
    /// the 3 left. Buying without a charge keeps nothing.
    #[test]
    fn buying_charges_keeps_and_applies() {
        let mut fixture = crate::world::tests::Fixture::new();
        let mut world = fixture.world(5);
        let categories = categories();
        let mut record = Record::default();
        record.set_points(30);
        let list = [pack(0, 2), pack(0, 2), pack(0, 2)];
        let bought = world.buy_powers((&mut record, 1), &categories, &list, (true, true));
        assert_eq!(bought, 2, "the third is refused");
        assert_eq!((record.available, record.powers()), (3, &[pack(0, 2), pack(0, 2)][..]));
        let mut free = Record::default();
        assert!(world.buy_power((&mut free, 1), &categories, pack(0, 2), (false, true)));
        assert!(free.powers().is_empty() && !free.unchanged, "applied, not kept");
    }

    /// At setup the population code waits while the others apply; the waiting list empties
    /// once applied. A code in a category not held stops either pass with error 13.
    #[test]
    fn population_powers_wait_for_the_limit() {
        let mut fixture = crate::world::tests::Fixture::new();
        let mut world = fixture.world(5);
        let categories = categories();
        let mut record = Record::default();
        record.powers[..2].copy_from_slice(&[pack(0, 21), pack(0, 2)]);
        record.power_count = 2;
        assert_eq!(world.reapply_powers(&mut record, 1, &categories), 0);
        assert_eq!(record.deferred(), &[pack(0, 21)]);
        assert_eq!(world.apply_deferred_powers(&mut record, 1, &categories), 0);
        assert!(record.deferred().is_empty());
        record.powers[2] = pack(9, 2);
        record.power_count = 3;
        assert_eq!(world.reapply_powers(&mut record, 1, &categories), NOT_APPLIED);
    }

    /// A limit changed in the editor (`EEWorld::SetPopulationLimit` 005311af): with a limit of
    /// 20 and one player, a population share worth 0.25 makes the bonus 5 (`+0xb1c`) and a
    /// tech adds 5 of its own (`+0xb20`), a cap of 30. Changing the limit to 40 zeroes the
    /// first and applies the share again to nature, trunc(40 × 0.25 + 0.5) = 10, so the player
    /// keeps only its tech's five over the new share, 45, and nature's cap is 50.
    #[test]
    fn a_limit_change_moves_the_civilizations_bonus_to_nature() {
        let mut fixture = crate::world::tests::Fixture::new();
        let mut world = fixture.world(5);
        let mut categories = categories();
        categories[0].values[20] = 0.25;
        world.set_population_limit(20);
        let mut record = Record::default();
        record.powers[0] = pack(0, 21);
        record.power_count = 1;
        assert_eq!(world.set_up_civilization(&mut record, 1, &categories), 0);
        world.population_tech_bonus[1] = 5;
        assert_eq!(world.base_population_cap(1), Some(30), "the share, its bonus and the tech's");
        assert_eq!(world.change_population_limit(40, &[(1, &record)], &categories), 1);
        assert_eq!(world.population_bonus[1], 0, "zeroed");
        assert_eq!(world.population_tech_bonus[1], 5, "the tech's kept");
        assert_eq!(world.base_population_cap(1), Some(45));
        assert_eq!(world.population_bonus[0], 10, "nature takes the share");
        assert_eq!(world.base_population_cap(0), Some(50));
        // `SetPlayerCount` with the same count runs the same passes on the same share: nature
        // gains the share once more, trunc(50 × 0.25 + 0.5) = 13 on its own cap of 50.
        let in_use = u32::from(world.players_in_use);
        assert_eq!(world.change_player_count(in_use, &[(1, &record)], &categories), 1);
        assert_eq!(world.base_population_cap(1), Some(45), "the player's as before");
        assert_eq!(world.population_bonus[0], 23, "nature's grows again");
    }

    /// A premade civilization (`FUN_00668465`) keeps every code and has earned their prices:
    /// 12 for the first pick of category 0 slot 2, then 3 + 38 = 41 for slot 3 after it, 53
    /// in all, with nothing left to spend.
    #[test]
    fn a_premade_civilization_earns_its_prices() {
        let categories = categories();
        let record = Record::premade(&categories, b"Rome", &[pack(0, 2), pack(0, 3)]);
        assert_eq!(record.powers(), &[pack(0, 2), pack(0, 3)]);
        assert_eq!((record.total, record.available), (53, 0));
        assert_eq!(record.name(), b"Rome");
        assert!(!record.unchanged && record.points_untouched, "set, never added");
    }

    /// The manager lists 35 × 37 codes, category 0 slot 1 first and category 34 slot 37
    /// last, and stops when its buffer is full.
    #[test]
    fn every_power_is_listed_in_order() {
        let mut all = [0u16; UPGRADES_MAX];
        assert_eq!(upgrades(&mut all), UPGRADES_MAX);
        assert_eq!((all[0], all[1], all[37]), (1, 2, 0x41));
        assert_eq!(all[UPGRADES_MAX - 1], 34 << 6 | 37);
        let mut few = [0u16; 3];
        assert_eq!(upgrades(&mut few), 3);
        assert_eq!(few, [1, 2, 3]);
        let mut seen = 0;
        assert!(!super::for_each_level(2, &mut |_, _, slot| {
            seen += 1;
            slot < 4
        }));
        assert_eq!(seen, 4, "stopped where the visitor said");
        assert!(!super::for_each_level(35, &mut |_, _, _| true), "past the manager");
    }
}
