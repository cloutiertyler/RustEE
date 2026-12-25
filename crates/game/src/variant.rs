//! The game variant's factors (`dbgamevariant`; `notes/players.md` 6 and 7).
//!
//! A game plays under one variant (Scenarios, Tournament or Standard), looked up from the
//! world's copy of the options every time it is read (`FUN_004aa988(DAT_009187f8)`). Besides
//! the gather-time and calamity factors (kept elsewhere), the simulation reads:
//!
//! - the delivered-resource factor: a drop-off credits `round(load × factor)` before the
//!   garrison bonus (`FUN_0062f4d3`, variant `+0x2c`);
//! - the epoch factors: an epoch's price is its cost times the advance factor, and times the
//!   same-epoch factor while the player's current epoch is its starting one, or the
//!   one-apart factor when it is one past it (`EETechTreeEpoch::GetCost` 005bd5d2);
//! - the bonus unit set: a unit or building in it costs its factor times as much
//!   (`EETechTreeNode::GetCost` 005be8b4);
//! - the building morale bonus, added to every morale-from-buildings area effect's strength
//!   (`EEAEMoraleFromBuildings` 006641ca, variant `+0x74`);
//! - the ten unit-set factors: at the start every player's classes in a set gain the factor's
//!   share of their base hit points ([`World::start_variant_hit_points`]), which Tournament's
//!   negative ones take away; a wonder's power adds its own share ([`crate::wonders`]).

use crate::scalar::X87;
use crate::world::{PLAYER_COUNT_MAX, STOCKPILE_SLOTS, World};

/// The largest factor a variant may carry; the data's are under 3.
pub const FACTOR_MAX: f32 = 100.0;
/// The largest building morale bonus kept (morale itself tops out at 10).
pub const MORALE_BONUS_MAX: i32 = 10;

/// The variant's factors the simulation reads; [`Variant::NEUTRAL`] changes nothing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Variant {
    /// dbgamevariant `0xbc`: 1 in every shipped variant.
    pub delivered_factor: f32,
    /// `0xc0`, `0xd0` and `0xd4`: Standard 2.64, 0.5, 0.8; Tournament 1, 0.2, 0.5.
    pub epoch_factor: f32,
    pub epoch_factor_same_epoch: f32,
    pub epoch_factor_one_epoch_apart: f32,
    /// `0xdc` and `0xd8`: Standard doubles wonders (set 132), Tournament raises set 108 by 1.2.
    pub bonus_set: i32,
    pub bonus_set_factor: f32,
    /// `0xc8`: Standard 2, the others 0.
    pub building_morale_bonus: i32,
    /// The ten (factor, unit set) pairs at `0x6c + 8k` (`EEGameVariant+0x4` and `+0x48`):
    /// Tournament's −0.5, −0.7 and −0.4 on sets 141, 144 and 143, the rest 0 and none (−1).
    pub unit_set_factors: [f32; UNIT_SET_PAIRS],
    pub unit_sets: [i32; UNIT_SET_PAIRS],
}

/// The (factor, unit set) pairs a variant holds.
pub const UNIT_SET_PAIRS: usize = 10;

impl Variant {
    pub const NEUTRAL: Variant = Variant {
        delivered_factor: 1.0,
        epoch_factor: 1.0,
        epoch_factor_same_epoch: 1.0,
        epoch_factor_one_epoch_apart: 1.0,
        bonus_set: -1,
        bonus_set_factor: 1.0,
        building_morale_bonus: 0,
        unit_set_factors: [0.0; UNIT_SET_PAIRS],
        unit_sets: [-1; UNIT_SET_PAIRS],
    };

    /// The variant with every factor positive, finite and at most [`FACTOR_MAX`] (1 where
    /// not), and the morale bonus within ±[`MORALE_BONUS_MAX`].
    pub fn sane(self) -> Variant {
        let sane = Variant {
            delivered_factor: sane_factor(self.delivered_factor),
            epoch_factor: sane_factor(self.epoch_factor),
            epoch_factor_same_epoch: sane_factor(self.epoch_factor_same_epoch),
            epoch_factor_one_epoch_apart: sane_factor(self.epoch_factor_one_epoch_apart),
            bonus_set: self.bonus_set.max(-1),
            bonus_set_factor: sane_factor(self.bonus_set_factor),
            building_morale_bonus: self
                .building_morale_bonus
                .clamp(-MORALE_BONUS_MAX, MORALE_BONUS_MAX),
            unit_set_factors: self
                .unit_set_factors
                .map(|f| if f.is_finite() && f.abs() <= FACTOR_MAX { f } else { 0.0 }),
            unit_sets: self.unit_sets.map(|set| set.max(-1)),
        };
        assert!(sane.is_sane(), "sanitized");
        assert!(sane.bonus_set >= -1, "a set or none");
        sane
    }

    /// Whether every factor is in range, as a loaded save must be.
    pub fn is_sane(&self) -> bool {
        let factors = self.factors();
        let factors_sane = factors.iter().all(|f| f.is_finite() && *f > 0.0 && *f <= FACTOR_MAX);
        assert_eq!(factors.len(), 5, "five factors");
        factors_sane
            && self.unit_set_factors.iter().all(|f| f.is_finite() && f.abs() <= FACTOR_MAX)
            && self.unit_sets.iter().all(|set| *set >= -1)
            && self.bonus_set >= -1
            && self.building_morale_bonus.unsigned_abs() <= MORALE_BONUS_MAX.unsigned_abs()
    }

    /// The five factors, in save order.
    pub(crate) fn factors(&self) -> [f32; 5] {
        let factors = [
            self.delivered_factor,
            self.epoch_factor,
            self.epoch_factor_same_epoch,
            self.epoch_factor_one_epoch_apart,
            self.bonus_set_factor,
        ];
        assert_eq!(factors[0].to_bits(), self.delivered_factor.to_bits(), "save order");
        assert_eq!(factors[4].to_bits(), self.bonus_set_factor.to_bits(), "save order");
        factors
    }
}

/// What `dbgamevariant` says of one variant: the two factors kept outside [`Variant`] and it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Factors {
    /// `0xc4`, the gather-time factor ([`World::set_gather_factor`]).
    pub gather: f32,
    /// `0xe0`, which the calamity classes load with (`crate::calamity::load_classes`).
    pub calamity_damage: f32,
    pub variant: Variant,
}

/// The variants the base game's table holds: Scenarios, Tournament and Standard.
const BASE_VARIANTS: u32 = 3;

/// What NeoEE's own `dbgamevariant` adds after them (`notes/neoee.md` 4), each a base
/// record
/// with a few fields changed: Hyperion (3) and DeathMatch (4) are Tournament, with gather times
/// of nothing and a morale bonus of -2, and with half the gather times; Medium (5) is Standard
/// with a gather factor of 1.33 and a morale bonus of 1. The base's place, then the two fields.
const NEOEE_VARIANTS: [(u32, f32, i32); 3] = [(1, 0.0, -2), (1, 0.5, 0), (2, 1.33, 1)];

/// How many variants there are to choose from: `dbgamevariant`'s, and after the base game's
/// three the ones NeoEE adds. A room names its variant by its place, so a machine with the base
/// game's table must know them too.
pub fn count(file: &[u8]) -> Result<u32, db::Error> {
    let table = db::Table::parse(file, db::generated::dbgamevariant::RECORD_BYTES)?;
    assert!(table.count() as usize <= file.len(), "records within the file");
    assert!(!file.is_empty(), "a table read");
    let added = u32::try_from(NEOEE_VARIANTS.len()).expect("three");
    Ok(if table.count() == BASE_VARIANTS { BASE_VARIANTS + added } else { table.count() })
}

/// The variant at `position` of `dbgamevariant`'s bytes in file order (0 Scenarios, 1
/// Tournament, 2 Standard), a position past the list counting as 0 (`FUN_00524b8f`,
/// `notes/players.md` 6): neutral without a record, every factor sane.
pub fn read(file: &[u8], position: u32) -> Result<Factors, db::Error> {
    let position = if position < count(file)? { position } else { 0 };
    let held = db::Table::parse(file, db::generated::dbgamevariant::RECORD_BYTES)?.count();
    let Some(added) = position.checked_sub(held).filter(|_| held > 0) else {
        return read_record(file, position);
    };
    let (base, gather, morale) = NEOEE_VARIANTS[crate::map::index(added)];
    let mut factors = read_record(file, base)?;
    factors.gather = gather;
    factors.variant.building_morale_bonus = morale;
    assert!(held == BASE_VARIANTS && base < held, "a base record's");
    assert!(factors.variant.is_sane(), "in range");
    Ok(factors)
}

/// The variant the record at `position` holds.
fn read_record(file: &[u8], position: u32) -> Result<Factors, db::Error> {
    use db::generated::dbgamevariant::{RECORD_BYTES, Row};
    let table = db::Table::parse(file, RECORD_BYTES)?;
    let kept = if position < table.count() { position } else { 0 };
    let Some(r) = table.record(kept).and_then(Row::new) else {
        return Ok(Factors { gather: 1.0, calamity_damage: 1.0, variant: Variant::NEUTRAL });
    };
    let variant = Variant {
        delivered_factor: r.delivered_resource_factor(),
        epoch_factor: r.epoch_advance_factor(),
        epoch_factor_same_epoch: r.epoch_advance_factor_same_epoch(),
        epoch_factor_one_epoch_apart: r.epoch_advance_factor_one_epoch_apart(),
        bonus_set: r.bonus_unit_set(),
        bonus_set_factor: r.bonus_unit_set_factor(),
        building_morale_bonus: r.building_morale_bonus(),
        unit_set_factors: [
            r.unit_set_01_factor(),
            r.unit_set_02_factor(),
            r.unit_set_03_factor(),
            r.unit_set_04_factor(),
            r.unit_set_05_factor(),
            r.unit_set_06_factor(),
            r.unit_set_07_factor(),
            r.unit_set_08_factor(),
            r.unit_set_09_factor(),
            r.unit_set_10_factor(),
        ],
        unit_sets: [
            r.unit_set_01(),
            r.unit_set_02(),
            r.unit_set_03(),
            r.unit_set_04(),
            r.unit_set_05(),
            r.unit_set_06(),
            r.unit_set_07(),
            r.unit_set_08(),
            r.unit_set_09(),
            r.unit_set_10(),
        ],
    };
    let factors = Factors {
        gather: sane_gather(r.gather_time_factor()),
        calamity_damage: sane_factor(r.calamity_damage_factor()),
        variant: variant.sane(),
    };
    assert!(factors.variant.is_sane(), "sanitized");
    assert!(factors.gather >= 0.0 && factors.calamity_damage > 0.0, "no negative factor");
    Ok(factors)
}

/// A gather factor: as [`sane_factor`], but 0 is one. NeoEE's Hyperion has it, and every gather
/// period then rounds to 0: a gatherer acts each tick (`EEUCBasicCitizen::UpdateUnit` 005ffd95
/// acts whenever `u+0x2b8` is 0).
pub(crate) fn sane_gather(factor: f32) -> f32 {
    let sane = if factor == 0.0 { 0.0 } else { sane_factor(factor) };
    assert!(sane >= 0.0, "no negative factor");
    assert!(sane <= FACTOR_MAX, "a bounded factor");
    sane
}

/// A positive, finite factor of the data's order, or 1.
fn sane_factor(factor: f32) -> f32 {
    let sane = if factor.is_finite() && factor > 0.0 { factor.min(FACTOR_MAX) } else { 1.0 };
    assert!(sane > 0.0, "a positive factor");
    assert!(sane <= FACTOR_MAX, "a bounded factor");
    sane
}

/// The original's price nudge (`DAT_00827ac0`).
pub(crate) const PRICE_NUDGE: f32 = 0.0001;

/// `cost × factor`, truncated after the original's 0.0001 nudge: the tail of
/// `EETechTreeNode::GetCost` (005be9db to 005be9e7) for a tech that makes nothing, `fild`,
/// `fmul`, `fadd` left on the stack and `_ftol` of the unrounded sum.
pub(crate) fn scaled_cost(cost: i32, factor: f32) -> i32 {
    assert!(factor.is_finite() && factor >= 0.0, "a price factor");
    let scaled = (X87::load_double(f64::from(cost)) * factor + PRICE_NUDGE).truncate();
    assert!(cost < 0 || scaled >= 0, "a price is not negative");
    assert!(factor != 1.0 || scaled == cost, "1 keeps it");
    scaled
}

/// The same tail for a tech that makes a class (005be9d0 to 005be9e7): the class's price
/// factor (`stats+0x90`, `1 −` its cost cut) times the cost (`fimul`), times `factor`, plus the
/// nudge, all on the stack, then `_ftol`. A wonder of an epoch far past the player's has a factor
/// below 0 ([`World::wonder_factor`]) and so a price below 0, which is paid (and given back) as
/// any other: nothing in `GetCost`, `CanAfford` or `PayCost` holds it at 0.
pub(crate) fn class_cost(cost: i32, class_factor: f32, factor: f32) -> i32 {
    assert!(class_factor.is_finite() && class_factor >= 0.0, "a class's price factor");
    assert!(factor.is_finite(), "a price factor");
    let product = X87::load(class_factor) * X87::load_double(f64::from(cost));
    let scaled = (product * factor + PRICE_NUDGE).truncate();
    assert!(cost < 0 || factor < 0.0 || scaled >= 0, "a price is not negative");
    scaled
}

impl World<'_> {
    /// Sets the game variant's factors, before the first tick; a factor out of range counts
    /// as 1 ([`Variant::sane`]).
    pub fn set_variant(&mut self, variant: Variant) {
        assert!(!self.over, "the variant is chosen before the game ends");
        self.variant = variant.sane();
        assert_eq!(self.variant, variant.sane(), "the variant as given, made sane");
        assert!(self.variant.is_sane(), "kept sane");
    }

    /// The game variant's factors.
    pub fn variant(&self) -> Variant {
        assert!(self.variant.is_sane(), "kept sane");
        assert!(self.variant.bonus_set >= -1, "a set or none");
        self.variant
    }

    /// Sets `player`'s starting epoch (`EETechTree+0x4e8`), as a scenario's tree or the game
    /// settings give it.
    pub fn set_starting_epoch(&mut self, player: u8, epoch: u8) {
        assert!(epoch < crate::techs::EPOCH_COUNT, "epochs run 0 to 13");
        assert!(self.player(player).is_some(), "only players in the game have epochs");
        self.starting_epochs[usize::from(player)] = epoch;
        assert_eq!(self.starting_epoch(player), epoch);
    }

    /// `player`'s starting epoch.
    pub fn starting_epoch(&self, player: u8) -> u8 {
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player slot");
        let epoch = self.starting_epochs[usize::from(player)];
        assert!(epoch < crate::techs::EPOCH_COUNT, "an epoch");
        epoch
    }

    /// What `player` pays for a research tech or an epoch now: an epoch's cost scaled by the
    /// variant's epoch factors (`EETechTreeEpoch::GetCost`), a plain tech's as it stands.
    pub fn research_price(&self, player: u8, tech: &crate::techs::Tech) -> [i32; STOCKPILE_SLOTS] {
        self.research_price_at(player, tech, None)
    }

    /// [`World::research_price`] at `producer`: a plain tech's costs at that producer
    /// ([`crate::techs::Tech::costs_at`], `GetCost` 005be8b4); an epoch's are its record's.
    pub fn research_price_at(
        &self,
        player: u8,
        tech: &crate::techs::Tech,
        producer: Option<u16>,
    ) -> [i32; STOCKPILE_SLOTS] {
        assert!(tech.object < 0 || !tech.is_epoch(), "epochs make nothing");
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player slot");
        if !tech.is_epoch() {
            return tech.costs_at(producer);
        }
        let variant = self.variant;
        let current = self.player(player).map_or(0, |p| p.epoch);
        // The original compares unsigned: an epoch below the start is neither case.
        let factor = match current.wrapping_sub(self.starting_epoch(player)) {
            0 => variant.epoch_factor * variant.epoch_factor_same_epoch,
            1 => variant.epoch_factor * variant.epoch_factor_one_epoch_apart,
            _ => variant.epoch_factor,
        };
        let price = tech.costs.map(|c| scaled_cost(c, factor));
        assert!(factor > 0.0, "a positive factor");
        assert!(price.iter().all(|c| *c >= 0), "a price is not negative");
        price
    }

    /// The variant's factor on making `class`: its bonus set's factor for a member, else 1.
    pub(crate) fn variant_class_factor(&self, class: u16) -> f32 {
        let variant = self.variant;
        let member = variant.bonus_set >= 0 && self.rules.catalog.in_set(variant.bonus_set, class);
        let factor = if member { variant.bonus_set_factor } else { 1.0 };
        assert!(variant.bonus_set_factor > 0.0, "a sane variant");
        assert!(factor > 0.0, "a positive factor");
        assert!(member || factor == 1.0, "only members change");
        factor
    }

    /// The variant's factor for `class` (`FUN_0040f834`): the factor of the first pair whose set
    /// (a position above 0) holds the class, else 0.
    pub(crate) fn variant_set_factor(&self, class: u16) -> f32 {
        let variant = self.variant;
        let mut factor = 0.0;
        for (f, set) in variant.unit_set_factors.iter().zip(variant.unit_sets) {
            if set > 0 && self.rules.catalog.in_set(set, class) {
                factor = *f;
                break;
            }
        }
        assert!(factor.is_finite(), "a sane variant");
        assert!(factor.abs() <= FACTOR_MAX, "a bounded factor");
        factor
    }

    /// The hit points a tech's share of `class` is taken of (005ba8eb..005ba90a): the class's
    /// times the variant's factor and 1.0, truncated, so that Tournament's halved units gain
    /// half of what a standard game's do.
    pub(crate) fn variant_hit_points(&self, class: u16) -> i32 {
        let base = self.rules.classes[usize::from(class)].hit_points;
        let factor = X87::load(self.variant_set_factor(class)) + 1.0f32;
        let points = (factor * X87::load_double(f64::from(base))).truncate();
        assert!(factor != X87::load(1.0) || i64::from(points) == i64::from(base), "no factor");
        assert!(factor.double().is_finite(), "a sane variant");
        points
    }

    /// The variant's hit points, as the players are made (`CreatePlayers_0052f327`, after each
    /// tree's start replay): each class of each player, the world's too, takes
    /// `ApplyCivilizationHitPoints_00638c1b` with the variant's factor for it
    /// ([`World::variant_set_factor`]). Tournament halves set 141's, and takes 0.7 of set 144's
    /// and 0.4 of set 143's. `loading` is `DAT_00918e98`, up for a scenario, a saved game or a
    /// campaign: the units standing then keep the hit points the file gives them, where a
    /// generated game's are scaled with their class.
    pub fn start_variant_hit_points(&mut self, loading: bool) {
        assert!(loading || !self.over, "only a saved game may be decided already");
        let classes = u16::try_from(self.rules.classes.len()).expect("under CLASS_COUNT_MAX");
        for owner in 0..self.player_count() {
            for class in 0..classes {
                let factor = self.variant_set_factor(class);
                // A factor of 0 leaves the maximum and every unit as they are.
                if factor != 0.0 {
                    self.apply_hit_points(owner, class, factor, !loading);
                }
            }
        }
        assert!(self.variant.is_sane(), "kept sane");
    }

    /// What a drop-off of `load` credits before the garrison bonus: `round(load × factor)`
    /// (`FUN_0062f4d3`).
    pub(crate) fn delivered(&self, load: i32) -> i32 {
        assert!(load >= 0, "a load");
        #[allow(clippy::cast_precision_loss, reason = "a load under 2^24")]
        let amount = crate::scalar::round_ties_even(load as f32 * self.variant.delivered_factor);
        let amount = amount.max(0);
        assert!(amount >= 0, "a credit");
        assert!(self.variant.delivered_factor != 1.0 || amount == load, "1 keeps it");
        amount
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::Variant;
    use crate::world::tests::Fixture;
    use std::vec;

    /// A table of the base game's three variants is gone on with by NeoEE's three: Tournament's
    /// record with gather times of nothing and a morale bonus of -2, the same with half the
    /// gather times, and Standard's with 1.33 and 1; a place past them is still the first.
    #[test]
    fn the_base_table_is_gone_on_with_by_neoees_variants() {
        use db::generated::dbgamevariant::RECORD_BYTES;
        let mut file = std::vec![0u8; 4 + 3 * RECORD_BYTES as usize];
        file[..4].copy_from_slice(&3u32.to_le_bytes());
        for (at, epoch) in [1.0f32, 2.0, 3.0].into_iter().enumerate() {
            let place = 4 + at * RECORD_BYTES as usize + 0xc0;
            file[place..place + 4].copy_from_slice(&epoch.to_le_bytes());
            file[place + 4..place + 8].copy_from_slice(&1.0f32.to_le_bytes());
        }
        assert_eq!(super::count(&file).unwrap(), 6);
        let found = [0, 1, 2, 3, 4, 5, 6].map(|position| {
            let read = super::read(&file, position).unwrap();
            (read.variant.epoch_factor, read.gather, read.variant.building_morale_bonus)
        });
        let own = [(1.0, 1.0, 0), (2.0, 1.0, 0), (3.0, 1.0, 0)];
        assert_eq!(found[..3], own);
        assert_eq!(found[3..], [(2.0, 0.0, -2), (2.0, 0.5, 0), (3.0, 1.33, 1), (1.0, 1.0, 0)]);
        file[..4].copy_from_slice(&2u32.to_le_bytes());
        file.truncate(4 + 2 * RECORD_BYTES as usize);
        assert_eq!(super::count(&file).unwrap(), 2, "another list stands alone");
    }

    /// Standard's factors.
    fn standard() -> Variant {
        Variant {
            epoch_factor: 2.64,
            epoch_factor_same_epoch: 0.5,
            epoch_factor_one_epoch_apart: 0.8,
            bonus_set: 132,
            bonus_set_factor: 2.0,
            building_morale_bonus: 2,
            ..Variant::NEUTRAL
        }
    }

    /// An epoch costing 100 food under Standard: from the starting epoch it costs 2.64 × 0.5,
    /// one epoch on 2.64 × 0.8, further on 2.64; neutral factors leave it at 100, and a plain
    /// tech is never scaled. Ordering the epoch pays the scaled price.
    #[test]
    fn epochs_cost_the_variants_factors() {
        let mut fixture = Fixture::new();
        let epoch = |id| crate::techs::Tech {
            id,
            costs: [0, 0, 100, 0, 0, 0, 0],
            producers: [4, 0, 0, 0],
            producer_count: 1,
            ..Default::default()
        };
        fixture.techs.extend([epoch(1), epoch(4), epoch(9700)]);
        fixture.techs.sort_by_key(|t| t.id);
        let mut world = fixture.world(5);
        let find = |id| *crate::techs::find(world.rules.techs, id).unwrap();
        let (first, later, plain) = (find(1), find(4), find(9700));
        assert_eq!(world.research_price(1, &first)[2], 100, "neutral");
        world.set_variant(standard());
        assert_eq!(world.research_price(1, &first)[2], 132, "from the start: 2.64 x 0.5");
        world.set_epoch(1, 1);
        assert_eq!(world.research_price(1, &first)[2], 211, "one on: 2.64 x 0.8");
        world.set_epoch(1, 3);
        assert_eq!(world.research_price(1, &later)[2], 264, "further: 2.64");
        world.set_starting_epoch(1, 3);
        assert_eq!(world.research_price(1, &later)[2], 132, "a later start resets it");
        assert_eq!(world.research_price(1, &plain)[2], 100, "plain techs are not scaled");
        world.set_epoch(1, 0);
        world.set_starting_epoch(1, 0);
        world.set_stockpile(1, [0, 0, 1000, 0, 0, 0, 0]);
        let center = world.spawn(1, 4, 6.5, 6.5, None).unwrap();
        world.order_research(1, center, 1);
        assert_eq!(world.player(1).unwrap().stockpile[2], 1000 - 132, "paid as priced");
        world.order_dequeue(1, center, 1);
        assert_eq!(world.player(1).unwrap().stockpile[2], 1000, "refunded as priced");
    }

    /// Standard doubles the price of a class in its bonus set (132) and leaves others alone;
    /// a civilization's cut applies after it.
    #[test]
    fn the_bonus_set_costs_more() {
        let mut fixture = Fixture::new();
        let mut sets = vec![[0u64; crate::effects::SET_WORDS]; 133];
        sets[132][0] = 1 << 4;
        fixture.sets = sets;
        let mut world = fixture.world(5);
        let costs = [0, 0, 30, 0, 0, 15, 0];
        let tech = crate::techs::Tech { costs, ..crate::techs::Tech::default() };
        assert_eq!(world.price(1, 4, &tech), costs, "neutral");
        world.set_variant(standard());
        assert_eq!(world.price(1, 4, &tech), [0, 0, 60, 0, 0, 30, 0], "a wonder doubled");
        assert_eq!(world.price(1, 1, &tech), costs, "a fighter is not in the set");
    }

    /// Tournament's factor of −0.5 halves a class of its set for every player as the game starts:
    /// a generated game's units with it, a loaded one's kept as the file has them; a class in
    /// no set is as it was.
    #[test]
    fn the_start_takes_the_variants_hit_points() {
        for loading in [false, true] {
            let mut fixture = Fixture::new();
            let mut sets = vec![[0u64; crate::effects::SET_WORDS]; 142];
            sets[141][0] = 1 << 1;
            fixture.sets = sets;
            let mut world = fixture.world(5);
            let soldier = world.spawn(1, 1, 5.5, 6.5, None).unwrap();
            let (base, other) = (world.kind(1, 1).hit_points, world.kind(1, 4).hit_points);
            let mut variant = Variant::NEUTRAL;
            (variant.unit_set_factors[0], variant.unit_sets[0]) = (-0.5, 141);
            world.set_variant(variant);
            world.start_variant_hit_points(loading);
            let halved = base / 2;
            assert_eq!(halved * 2, base, "an even base, so no rounding");
            for owner in 0..world.player_count() {
                assert_eq!(world.kind(owner, 1).hit_points, halved, "half the base");
                assert_eq!(world.kind(owner, 4).hit_points, other, "in no set");
            }
            let left = world.unit(soldier).unwrap().hit_points;
            assert_eq!(left, if loading { base } else { halved }, "loading {loading}");
            // A tech's tenth is a tenth of the halved points (005ba8eb).
            let tenth = crate::effects::Effect {
                kind: 2,
                object: 1,
                attribute: 6,
                multiply: 0.1,
                ..Default::default()
            };
            world.change_stat(1, 1, &tenth);
            assert_eq!(world.kind(1, 1).hit_points, halved + halved / 10, "of what it has");
        }
    }

    /// Prices truncate the unrounded `cost × factor + 0.0001` as `_ftol` does: 10000 × 0.7f
    /// is 6999.99988, which an `f32` product rounds up to 7000 but the stack keeps below it;
    /// 100 × 0.7f gives 70 either way. A class's factor joins the same chain.
    #[test]
    #[allow(clippy::cast_possible_truncation, reason = "the old conversion, for comparison")]
    fn prices_truncate_the_unrounded_chain() {
        let rounded_first = |cost: i32, factor: f32| (cost as f32 * factor + 0.0001) as i32;
        assert_eq!(super::scaled_cost(10_000, 0.7), 6999, "the stack's value");
        assert_eq!(rounded_first(10_000, 0.7), 7000, "an f32 product rounds up");
        assert_eq!(super::scaled_cost(100, 0.7), 70);
        assert_eq!(rounded_first(100, 0.7), 70, "agreeing away from the edge");
        assert_eq!(super::class_cost(10_000, 1.0, 0.7), 6999, "the class chain too");
        assert_eq!(super::class_cost(30, 0.5, 1.0), 15, "half price");
        // A repair's share is the factor, not a scale on a truncated price: 7 at half price
        // is 3.5, nine tenths of which is 3.15, where 0.9 of the price 3 gave 2.
        assert_eq!(super::class_cost(7, 0.5, 0.9), 3, "the share in the chain");
        assert_eq!(rounded_first(super::class_cost(7, 0.5, 1.0), 0.9), 2, "of a price");
        assert_eq!(super::class_cost(10, 1.0, 0.5), 5, "agreeing on whole prices");
    }

    /// The variant and the starting epochs enter the checksum and survive a save.
    #[test]
    fn the_variant_is_saved_and_checksummed() {
        let (mut first, mut second) = (Fixture::new(), Fixture::new());
        let mut played = first.world(9);
        let before = played.checksum();
        played.set_variant(standard());
        let varied = played.checksum();
        played.set_starting_epoch(1, 2);
        assert!(before != varied && varied != played.checksum(), "both checksummed");
        let mut bytes = vec![0u8; 1 << 20];
        let length = crate::save::save(&played, &mut bytes).unwrap() as usize;
        let mut loaded = second.world(1);
        crate::save::load(&mut loaded, &bytes[..length]).unwrap();
        crate::digest::assert_loaded(&loaded, &mut played);
        assert_eq!(loaded.variant(), standard());
        assert_eq!(loaded.starting_epoch(1), 2);
    }

    /// Delivered loads scale by the factor, rounded to nearest even; out-of-range factors count
    /// as 1.
    #[test]
    fn deliveries_scale() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(5);
        assert_eq!(world.delivered(15), 15, "neutral");
        world.set_variant(Variant { delivered_factor: 1.5, ..Variant::NEUTRAL });
        assert_eq!(world.delivered(15), 22, "22.5 rounds to even");
        assert_eq!(world.delivered(10), 15);
        world.set_variant(Variant { epoch_factor: f32::NAN, ..Variant::NEUTRAL });
        assert_eq!(world.variant(), Variant::NEUTRAL, "a bad factor counts as 1");
    }
}
