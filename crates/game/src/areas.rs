//! Area effects (`EEAreaEffect`, `notes/combat.md` 4.5): healing and morale around the units
//! whose classes carry them.
//!
//! Every 2000 ms (`FUN_00547742`, `FUN_00663dbd`) each unit's received morale is cleared, then
//! each living unit on the map offers its class's effects to the units within the template's
//! radius (a square for shape 1, a circle for 2) that are alive, on the map, finished, in the
//! template's unit set and of the players it covers (1 the source's, 2 those neither side holds
//! hostile, itself among them, 3 those the source holds hostile, 4 everyone; `World::covers`). Healing (kind 1) is kept
//! once a unit, the strongest rate offered (the first on a tie), and then adds
//! `round(2000 × 0.001 × rate)`, at least 1, up to the class's hit points, to hurt units other
//! than the source, outside a cinematic. Morale (kind 2 the template's
//! strength, 5 the owner's Houses in reach (`crate::building_morale`), 6 the hero's own
//! morale) keeps the strongest a unit receives, clamped
//! to 10: effects of one group do not stack. A unit keeps the effect itself, not its number
//! (`KeepStrongest` 00664edb, the first offered on a tie, sources in their players' lists'
//! order), and a blow asks the effect anew (`EEAEMorale::ModifyEventValue` 006640ba, slot 19):
//! so morale from buildings counts as the same beat's fourth pass left it, and a hero killed
//! since the beat lends nothing (006647db reads its hit points; [`World::morale_received`]). Damage a unit takes loses a tenth per point of
//! its morale. No draws are made.
//!
//! Immunities (kinds 3, 4) are recorded as bits; cloaking (8) cloaks the units it covers, and
//! the next beat's first pass (`ClearAreaEffects_005e948a`, slot 0x38: `EEAECloaking` 00663565)
//! gives them back their class's cloak (`crate::cloak`). The economy kind (7) is never applied in
//! the original (`notes/combat.md` 4.5.2).

use crate::scalar::X87;
use crate::world::World;

/// How often area effects apply, in game milliseconds.
pub const AREA_MILLISECONDS: u32 = 2000;
/// The same as the accumulator compares it.
#[allow(clippy::cast_precision_loss, reason = "2000 is exact")]
pub const AREA_MILLISECONDS_F32: f32 = AREA_MILLISECONDS as f32;
/// Morale's ceiling (`EEAEMorale::ModifyEventValue` clamps to 0..10).
pub const MORALE_MAX: u8 = 10;
/// The immunity bits area effects give: calamities (kind 3) and conversion (kind 4).
pub const CALAMITY_IMMUNE: u8 = 1;
pub const CONVERSION_IMMUNE: u8 = 2;
pub const SHIELDS: u8 = CALAMITY_IMMUNE | CONVERSION_IMMUNE;
/// The bit that marks a cloaking effect (kind 8) received at the last beat, and every bit a
/// unit's received effects may hold.
pub const CLOAK_RECEIVED: u8 = 4;
pub const RECEIVED: u8 = SHIELDS | CLOAK_RECEIVED;
const _: () = assert!(CLOAK_RECEIVED & SHIELDS == 0, "a bit of its own");
const _: () = assert!(AREA_MILLISECONDS % crate::time::TICK_MILLISECONDS == 0, "whole ticks");

/// `damage` as a unit with `morale` takes it: less a tenth of it per point, rounded
/// (`EEAEMorale::ModifyEventValue` 006640ba: `fild` the morale, `fmul` 0.1f, `fimul` the
/// damage, stored as a float, then `fistp`, ties to even).
pub fn under_morale(damage: u32, morale: u8) -> u32 {
    let morale = morale.min(MORALE_MAX);
    let share = X87::load(f32::from(morale)) * 0.1f32 * X87::load_double(f64::from(damage));
    let cut = u32::try_from(crate::scalar::round_ties_even(share.store())).unwrap_or(0);
    assert!(cut <= damage, "no more than the damage taken away");
    let taken = damage.saturating_sub(cut);
    assert!(taken <= damage, "morale only lessens damage");
    assert!(morale < MORALE_MAX || taken == 0 || damage == 0, "full morale takes it all");
    taken
}

/// The healing an effect of rate `rate` gives in `elapsed` ms (`EEAEHealing::ApplyToUnit`
/// 006636ad): `fild` the rate, `fld` the elapsed time, `fmul` 0.001f (`DAT_00826808`), `fmulp`,
/// stored as a float, then `fistp` (ties to even, the integer indefinite outside `i32`), and
/// anything below 2 made 1 (a signed compare, so a negative rate heals 1 too).
pub fn healed(rate: i32, elapsed: f32) -> u32 {
    assert!(elapsed.is_finite(), "a time");
    let product = (X87::load(elapsed) * 0.001f32 * X87::load_double(f64::from(rate))).store();
    let rounded = X87::load(product).round();
    let heal = if rounded < 2 { 1 } else { rounded.unsigned_abs() };
    assert!(heal >= 1, "healing heals");
    assert!(rate > 0 || heal == 1, "a rate of nothing or less heals the least");
    heal
}

/// The healing a unit keeps when offered `rate` while holding `held`
/// (`EEUnitAreaEffectList::AddAreaEffect` 00664e0b): the new effect replaces the held one only
/// when strictly stronger by slot 6 (`006636a6`, the template's `+0x40`) compared unsigned, so
/// the first offered wins a tie.
fn stronger_healing(held: Option<i32>, rate: i32) -> i32 {
    let kept = match held {
        Some(old) if unsigned(rate) <= unsigned(old) => old,
        _ => rate,
    };
    assert!(kept == rate || held == Some(kept), "one of the two");
    assert!(held.is_none_or(|old| unsigned(kept) >= unsigned(old)), "never weaker");
    kept
}

/// The bits of `value` as the unsigned compare (`jbe`) reads them.
fn unsigned(value: i32) -> u32 {
    u32::from_ne_bytes(value.to_ne_bytes())
}

/// The morale a military hero gives: its stats `+0xdc` rounded with `fistp`, ties to even
/// (`EEAEMoraleFromMilitaryHeroes::virtual_19` 006647f5), held to what morale can be.
fn hero_morale(strength: f32) -> u8 {
    assert!(strength.is_finite(), "a stat");
    let rounded = crate::scalar::round_ties_even(strength);
    let morale = u8::try_from(rounded.clamp(0, i32::from(MORALE_MAX))).expect("clamped");
    assert!(morale <= MORALE_MAX, "a morale");
    assert!((f32::from(morale) - strength.clamp(0.0, 10.0)).abs() <= 0.5, "the nearest");
    morale
}

/// A listed source of area effects as the beat's fifth pass took it
/// (`RebuildAreaEffectRegionList_00663cff` holds the effects themselves, each with its player
/// `+0x18`): they stay on the list until the next beat whatever becomes of the source, killed,
/// deleted, taken by another player or given other effects.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Source {
    pub owner: u8,
    pub class: u16,
    pub effects: [u16; 4],
}

/// The number of template `id` as [`Source`] keeps it: 0 for none.
fn effect_number(id: i32) -> u16 {
    let number = u16::try_from(id).unwrap_or(0);
    assert!(number == 0 || i32::from(number) == id, "the template's id");
    assert!(id <= i32::from(u16::MAX), "a table's row");
    number
}

/// The morale effect a unit holds between the beat's second pass and its fourth, as
/// `Unit::morale_from` keeps it there: the source's place in the table and the effect's among
/// the source's, never 0.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Offered {
    source: u32,
    slot: u8,
}

impl Offered {
    const HELD: u32 = 1 << 31;

    fn word(self) -> u32 {
        assert!(self.source < crate::units::UNIT_COUNT_MAX, "a unit of the table");
        assert!(self.slot < 4, "four effects a class");
        Self::HELD | u32::from(self.slot) << 24 | self.source
    }

    fn from_word(word: u32) -> Option<Self> {
        let slot = u8::try_from(word >> 24 & 3).expect("two bits");
        let offered = Self { source: word & 0xff_ffff, slot };
        assert!(word == 0 || offered.word() == word, "a word of ours");
        assert!(word == 0 || word & Self::HELD != 0, "never 0");
        (word != 0).then_some(offered)
    }
}

/// Whether the area effects' beat falls when the clock reads `tick` ticks. The original advances
/// its game clock at the start of a physics tick and then adds the tick's milliseconds to the
/// beat's accumulator, starting from 0 (`UpdateAreaEffectBeat_00547742`, reset in
/// `FUN_0054650e`), so the beat first reaches 2000 ms in the 40th tick (tick 39, whose clock
/// reads 40 ticks) and then every 40 ticks, never in tick 0 (`notes/parity.md` 5).
pub fn beat_due(tick: u32) -> bool {
    assert!(tick < u32::MAX / crate::time::TICK_MILLISECONDS, "a clock that does not wrap");
    let elapsed = tick * crate::time::TICK_MILLISECONDS;
    let due = elapsed > 0 && elapsed % AREA_MILLISECONDS == 0;
    assert!(!due || elapsed >= AREA_MILLISECONDS, "never before 2000 ms have passed");
    due
}

/// `value` rounded down, as the original's inlined floor does it (`fistp`, then one less when
/// the rounding went up).
fn floored(value: f32) -> i32 {
    assert!(value.is_finite(), "a coordinate");
    let whole = crate::scalar::round_ties_even(value);
    #[allow(clippy::cast_precision_loss, reason = "map coordinates are small")]
    let down = if whole as f32 > value { whole - 1 } else { whole };
    assert!(whole - down <= 1, "one at most");
    down
}

/// Whether a unit whose kept tile is `corner` is among those a source at `center` asks
/// (`ApplyAreaEffectsInRange_006637b3` through `CollectLivingUnitsInRect_00663f06`): the tile
/// (`+0x1c`, `+0x20`, a building's low corner) from the floor of the centre less `reach` to the
/// floor of the centre plus it, on each axis.
fn asked(center: (f32, f32), reach: f32, corner: (u32, u32)) -> bool {
    assert!(reach >= 0.0, "a reach");
    let within = |at: f32, tile: u32| {
        let tile = i32::try_from(tile).expect("a tile of the map");
        let low = floored((X87::load(at) - reach).store());
        let high = floored((X87::load(at) + reach).store());
        assert!(low <= high, "a span");
        (low..=high).contains(&tile)
    };
    within(center.0, corner.0) && within(center.1, corner.1)
}

/// Whether `point` lies in an area effect's shape of reach `reach` (already the scale times the
/// template's radius, stored as a float) around `center` (`AreaEffectCoversPoint_00664be9`):
/// shape 1 a square, `|dx|` stored as a float and `|dy|` left unrounded, each at most the reach;
/// shape 2 a circle, `GE2DPoint::DistanceTo` (`lle` 10001bd4: the squares' sum on the stack and
/// its root, unrounded) at most the reach; any other shape holds nothing.
fn shape_holds(shape: i32, reach: f32, center: (f32, f32), point: (f32, f32)) -> bool {
    assert!(reach.is_finite(), "a reach");
    let dx = (X87::load(point.0) - center.0).abs();
    let dy = (X87::load(point.1) - center.1).abs();
    assert!(dx >= 0.0 && dy >= 0.0, "distances");
    match shape {
        1 => dx.store() <= reach && dy <= reach,
        2 => (dx * dx + dy * dy).sqrt() <= reach,
        _ => false,
    }
}

/// Effects of one kind a search keeps at once: a late game has a few dozen Houses a player.
const REACHES_MAX: usize = 512;
/// A class's area effect slots.
const EFFECTS_A_UNIT: usize = 4;

/// The listed effects of one kind that count for one player, each with its shape, reach and
/// centre, taken from the units in slot order up to `next`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Reaches {
    asked: (i32, u8, bool),
    effects: [(i32, f32, (f32, f32)); REACHES_MAX],
    count: usize,
    next: u32,
}

impl World<'_> {
    /// On its 2000 ms beat, applies every unit's area effects (healing and morale).
    pub(crate) fn apply_areas(&mut self) {
        if !self.area_beat_due(AREA_MILLISECONDS_F32) {
            return;
        }
        let count = self.unit_count;
        for index in 0..count {
            // The first pass takes back what each unit received (`ClearAreaEffects_005e948a`
            // calls slot 0x38 on each): only cloaking's does anything (00663565).
            if self.units[crate::map::index(index)].shielded & CLOAK_RECEIVED != 0 {
                self.uncloak(index);
            }
            let unit = &mut self.units[crate::map::index(index)];
            (unit.morale, unit.shielded, unit.cloak_range) = (0, 0, 0);
            unit.morale_from = 0;
        }
        // Every player's units but the world's, each player's list from its head
        // (`ForEachUnit` 00630913 from slot 1, 00630944).
        for player in 1..crate::world::PLAYER_COUNT_MAX {
            let player = u8::try_from(player).expect("a slot");
            let mut next = self.owner_list(player).next();
            while let Some(source) = next {
                self.offer_effects(source);
                next = self.owner_list_after(source);
            }
        }
        self.recount_houses();
        self.keep_morale();
        self.keep_area_points();
        self.apply_healing();
        assert_eq!(self.unit_count, count, "effects make no units");
    }

    /// Unit `source` offers each of its class's effects (`ApplyAreaEffects_005ec018`): nothing
    /// for an unfinished one (`+0x340`), a dead one (its kill empties its list, 005ed43f) or one
    /// off the map, which reaches nobody.
    fn offer_effects(&mut self, source: u32) {
        let unit = &self.units[crate::map::index(source)];
        if !unit.alive || unit.held || unit.foundation {
            return;
        }
        let effects = self.class_of(unit).area_effects;
        if effects.iter().all(|id| *id <= 0) {
            return;
        }
        let unit = *unit;
        let widest = self.widest_reach(&unit);
        for (slot, id) in (0u8..).zip(effects) {
            if let Some(area) = self.area_of(id).filter(|a| matches!(a.kind, 1..=6 | 8)) {
                self.offer((source, widest), area, slot);
            }
        }
        assert!(widest >= 0.0, "a reach");
        assert!(!unit.deleted, "a unit of its player's list");
    }

    /// What each unit's kept morale effect gives once the fourth pass has counted the Houses:
    /// the count as it now stands, the template's strength, or the hero it is read from at each
    /// blow (slot 19: 00664202, 006640b3, 006647db).
    fn keep_morale(&mut self) {
        for index in 0..self.unit_count {
            let held = self.units[crate::map::index(index)].morale_from;
            let Some(kept) = Offered::from_word(held) else { continue };
            let from = &self.units[crate::map::index(kept.source)];
            let hero = if self.morale_kind(kept) == 6 { from.id } else { 0 };
            let most = i32::from(MORALE_MAX);
            let given = u8::try_from(self.offered_morale(kept).clamp(0, most)).expect("clamped");
            let unit = &mut self.units[crate::map::index(index)];
            (unit.morale, unit.morale_from) = (given, hero);
        }
        assert!(crate::map::index(self.unit_count) <= self.units.len(), "units of the table");
        assert!(self.units().iter().all(|u| u.morale <= MORALE_MAX), "a morale within its range");
    }

    /// The kind of the morale effect `offered`: 2, 5 or 6.
    fn morale_kind(&self, offered: Offered) -> i32 {
        let from = &self.units[crate::map::index(offered.source)];
        let id = self.class_of(from).area_effects[usize::from(offered.slot)];
        let kind = self.area_of(id).map_or(0, |area| area.kind);
        assert!(matches!(kind, 2 | 5 | 6), "a morale kind");
        kind
    }

    /// What the morale effect `offered` gives as it stands (slot 19, which slot 6 calls): a
    /// military hero's strength (006647db), the Houses counted (00664202), or the template's
    /// (006640b3).
    fn offered_morale(&self, offered: Offered) -> i32 {
        let from = &self.units[crate::map::index(offered.source)];
        let class = self.class_of(from);
        let strength = match self.morale_kind(offered) {
            6 => crate::scalar::round_ties_even(class.hero_morale),
            5 => i32::from(from.houses[usize::from(offered.slot)]),
            _ => {
                let area = self.area_of(class.area_effects[usize::from(offered.slot)]);
                area.map_or(0, |area| area.amount)
            }
        };
        assert!(from.alive, "offered in this beat");
        assert!(strength > i32::MIN, "a strength");
        strength
    }

    /// Unit `index` is offered a morale effect and keeps the strongest, compared unsigned, the
    /// first on a tie (`AddAreaEffect` 00664e0b, kinds 2, 5 and 6 one group).
    fn keep_stronger_morale(&mut self, index: u32, offered: Offered, strength: u32) {
        let held = Offered::from_word(self.units[crate::map::index(index)].morale_from);
        assert!(held != Some(offered), "offered once");
        assert_eq!(unsigned(self.offered_morale(offered)), strength, "as it stands");
        if held.is_none_or(|held| strength > unsigned(self.offered_morale(held))) {
            self.units[crate::map::index(index)].morale_from = offered.word();
        }
    }

    /// The morale unit `unit` fights with now (`ModifyEventValue` 006640ba asking slot 19): the
    /// kept effect's, a hero's read from the hero as it stands (006647db: its stats `+0xdc`
    /// rounded while it has hit points, nothing once it has none).
    pub(crate) fn morale_received(&self, unit: &crate::units::Unit) -> u8 {
        if unit.morale_from == 0 {
            return unit.morale;
        }
        let hero = self.unit(unit.morale_from).filter(|hero| hero.alive && hero.hit_points > 0);
        let morale = hero.map_or(0, |hero| hero_morale(self.class_of(hero).hero_morale));
        assert!(morale <= MORALE_MAX, "a morale");
        assert!(hero.is_some() || morale == 0, "a fallen hero lends none");
        morale
    }

    /// The template of area effect `id`, when it names one that reaches anything.
    fn area_of(&self, id: i32) -> Option<crate::effects::Area> {
        let area = usize::try_from(id).ok().and_then(|i| self.rules.catalog.areas.get(i));
        let found = area.filter(|a| id > 0 && a.radius > 0.0).copied();
        assert!(found.is_none_or(|a| a.radius > 0.0), "it reaches something");
        assert!(found.is_none() || id > 0, "a template's id");
        found
    }

    /// The widest radius of `unit`'s area effects (`ApplyAreaEffects_005ec018`: each one's
    /// `GetRadius`, compared on the stack and kept as a float), which bounds the units every one
    /// of them is offered to.
    fn widest_reach(&self, unit: &crate::units::Unit) -> f32 {
        let mut widest = 0.0f32;
        for id in self.class_of(unit).area_effects {
            let Some(area) = self.area_of(id) else { continue };
            let reach = self.effect_radius(area, Some(unit));
            if reach > widest {
                widest = reach.store();
            }
        }
        assert!(widest.is_finite(), "a reach");
        assert!(widest >= 0.0, "a distance");
        widest
    }

    /// The beat's fifth pass (`RebuildAreaEffectRegionList_00663cff`): the effects of every
    /// finished unit are listed, each at the point the fourth pass gave it
    /// (`EEUnitAreaEffectList::MoveAndUpdate` 00664f3d), and the questions about a point read
    /// that list until the next beat (`World::region_covers`).
    fn keep_area_points(&mut self) {
        let mut kept = 0u32;
        for index in 0..self.unit_count {
            let unit = &self.units[crate::map::index(index)];
            let listed = unit.alive
                && !unit.held
                && !unit.foundation
                && self.class_of(unit).area_effects.iter().any(|id| *id > 0);
            let point = listed.then_some((unit.x, unit.y));
            let source = if listed { self.area_source(unit) } else { Source::default() };
            let unit = &mut self.units[crate::map::index(index)];
            (unit.area_point, unit.area_source) = (point, source);
            kept += u32::from(listed);
        }
        assert!(kept <= self.unit_count, "a point a unit at most");
        assert!(crate::map::index(self.unit_count) <= self.units.len(), "units of the table");
    }

    /// `unit` as the region list holds its effects.
    pub(crate) fn area_source(&self, unit: &crate::units::Unit) -> Source {
        let effects = self.class_of(unit).area_effects.map(effect_number);
        assert!(usize::from(unit.owner) < crate::world::PLAYER_COUNT_MAX, "a player slot");
        assert!(usize::from(unit.class) < self.rules.classes.len(), "a class");
        Source { owner: unit.owner, class: unit.class, effects }
    }

    /// Whether an area effect of `kind` covers `point` for `player`
    /// (`AnyAreaEffectCoversPoint_00663bc8`; only the unused marching icons pass its list of
    /// sources to skip): the effects listed at
    /// the last beat, each where it stood then, its reach scaled as its source's stats stand
    /// now. `refusing` asks for an effect whose players leave `player` out
    /// (`RejectsPlayer_00664af7`), else for one that takes it in (`AffectsPlayer_00664a89`).
    pub(crate) fn region_covers(
        &self,
        kind: i32,
        point: (f32, f32),
        (player, refusing): (u8, bool),
    ) -> bool {
        let reach = self.region_reach(kind, (player, refusing));
        self.reaches(&reach, point)
    }

    /// The listed effects of `kind` that count for `player`, gathered once for a search that
    /// asks of many points while no unit changes ([`World::reaches`]).
    pub(crate) fn region_reach(&self, kind: i32, (player, refusing): (u8, bool)) -> Reaches {
        assert!(kind != 0, "a kind to look for");
        assert!(usize::from(player) < crate::world::PLAYER_COUNT_MAX, "a player slot");
        let mut reach = Reaches {
            asked: (kind, player, refusing),
            effects: [(0, 0.0, (0.0, 0.0)); REACHES_MAX],
            count: 0,
            next: 0,
        };
        self.gather_reaches(&mut reach);
        reach
    }

    /// Fills `reach` with the effects of the units from its `next` on, until it is full.
    fn gather_reaches(&self, reach: &mut Reaches) {
        let (kind, player, refusing) = reach.asked;
        reach.count = 0;
        while reach.next < self.unit_count && reach.count + EFFECTS_A_UNIT <= REACHES_MAX {
            let from = &self.units[crate::map::index(reach.next)];
            reach.next += 1;
            let Some(center) = from.area_point else { continue };
            let source = from.area_source;
            for id in source.effects.map(i32::from) {
                let Some(area) = self.area_of(id).filter(|a| a.kind == kind) else { continue };
                let wanted = if refusing {
                    self.rejects(area.players, source.owner, player)
                } else {
                    self.affects(area.players, source.owner, player)
                };
                if wanted {
                    let scale = self.kind(source.owner, source.class).reach.0;
                    let radius = (X87::load(area.radius) * scale).store();
                    reach.effects[reach.count] = (area.shape, radius, center);
                    reach.count += 1;
                }
            }
        }
        assert!(reach.count <= REACHES_MAX, "a bounded list");
        assert!(reach.next <= self.unit_count, "units of the table");
    }

    /// Whether one of the effects `reach` was gathered for holds `point`. When there were more
    /// than it keeps, the rest are read from the units, a list at a time.
    pub(crate) fn reaches(&self, reach: &Reaches, point: (f32, f32)) -> bool {
        let holds = |effects: &[(i32, f32, (f32, f32))]| {
            effects
                .iter()
                .any(|(shape, radius, center)| shape_holds(*shape, *radius, *center, point))
        };
        if holds(&reach.effects[..reach.count]) {
            return true;
        }
        if reach.next >= self.unit_count {
            return false;
        }
        let mut rest = *reach;
        for _ in 0..self.unit_count {
            if rest.next >= self.unit_count {
                break;
            }
            self.gather_reaches(&mut rest);
            if holds(&rest.effects[..rest.count]) {
                return true;
            }
        }
        assert!(rest.next >= self.unit_count, "every unit asked");
        false
    }

    /// Unit `source` offers `area` to every unit it covers among those within `widest` of it.
    fn offer(&mut self, (source, widest): (u32, f32), mut area: crate::effects::Area, slot: u8) {
        let from = self.units[crate::map::index(source)];
        let offered = Offered { source, slot };
        let morale = matches!(area.kind, 2 | 5 | 6);
        let strength = if morale { unsigned(self.offered_morale(offered)) } else { 0 };
        // `CoversUnit_006648a8` passes the source's scale (`GetRadiusScale_0066409a`) as a
        // float, and `00664be9` stores the scale times the template's radius as a float.
        area.radius = (X87::load(area.radius) * self.radius_scale(Some(&from))).store();
        assert!(area.radius >= 0.0, "a reach");
        assert!(area.radius.is_finite(), "a finite reach");
        // Those near enough, from the grid; every unit, should more stand there than it lists.
        // What one unit takes of an offer does not depend on another's, so the order is free.
        let square = crate::lookup::around((from.x, from.y), area.radius);
        let mut near = [0u32; crate::lookup::NEAR_MAX];
        let listed = self.near((square, square), &mut near, |_, _| true);
        let turns = listed.map_or(crate::map::index(self.unit_count), |count| count);
        for turn in 0..turns {
            let found = near.get(turn).copied().filter(|_| listed.is_some());
            let index = found.unwrap_or_else(|| u32::try_from(turn).expect("a slot"));
            let unit = &self.units[crate::map::index(index)];
            if !unit.alive || unit.held || !self.covers((from, area), unit) {
                continue;
            }
            let corner = unit.corner(self.class_of(unit).tile_size.max(1));
            if !asked((from.x, from.y), widest, corner) {
                continue;
            }
            if area.kind == 8 {
                // Cloaking's slot 1 (0066353e) cloaks every unit it covers as it is offered;
                // the strongest range is kept (`AddAreaEffect`, slot 6 is the range).
                let range = u8::try_from(area.range.clamp(0, 64)).expect("clamped");
                let covered = &mut self.units[crate::map::index(index)];
                (covered.cloaked, covered.shielded) = (true, covered.shielded | CLOAK_RECEIVED);
                covered.cloak_range = covered.cloak_range.max(range);
            } else if matches!(area.kind, 3 | 4) {
                let bit = if area.kind == 3 { CALAMITY_IMMUNE } else { CONVERSION_IMMUNE };
                self.units[crate::map::index(index)].shielded |= bit;
            } else if area.kind == 1 {
                // `006637b3` gives no unit its own healing; `EEAEHealing::Covers` (00663677)
                // takes only the hurt (`FUN_005edc82`: above 0, below the maximum, finished).
                let (most, hit_points) = (self.class_of(unit).hit_points, unit.hit_points);
                if index != source && hit_points > 0 && hit_points < most {
                    let held = &mut self.units[crate::map::index(index)].healing;
                    *held = Some(stronger_healing(*held, area.amount));
                }
            } else {
                self.keep_stronger_morale(index, offered, strength);
            }
        }
        assert!(strength == 0 || morale, "morale from morale kinds");
        assert!(area.radius >= 0.0, "a reach");
    }

    /// The beat's fourth pass for morale from buildings (`UpdateAreaEffects` 005f133d through
    /// `EEUnitAreaEffectList::MoveAndUpdate` 00664f3d, slot 17 `RecountBuildings` 00664214):
    /// every unit's kind-5 effects count the Houses in reach again, after this beat's offers
    /// gave the counts of the last. The original counts only an effect marked dirty, and every
    /// change to what it counts marks it, so counting each beat keeps the same numbers, but for
    /// one that a computer player asked before its first beat (`Unit::houses_held`): that one
    /// keeps the count it had where it was made.
    fn recount_houses(&mut self) {
        let mut counted = 0u32;
        let mut at = 0;
        while let Some(index) = self.kept_from(at) {
            at = index + 1;
            let unit = &self.units[crate::map::index(index)];
            if !unit.alive {
                continue;
            }
            // Copied only for a unit with an effect that counts Houses.
            let effects = self.class_of(unit).area_effects;
            let counts = effects.iter().any(|id| {
                usize::try_from(*id)
                    .ok()
                    .and_then(|i| self.rules.catalog.areas.get(i))
                    .is_some_and(|a| a.kind == 5 && a.radius > 0.0)
            });
            if !counts {
                continue;
            }
            let unit = *unit;
            self.units[crate::map::index(index)].houses_placed = true;
            for (slot, id) in effects.into_iter().enumerate() {
                if unit.houses_held >> slot & 1 != 0 {
                    continue;
                }
                let area =
                    usize::try_from(id).ok().and_then(|i| self.rules.catalog.areas.get(i)).copied();
                if let Some(area) = area.filter(|a| a.kind == 5 && a.radius > 0.0) {
                    let count = self.building_morale_count(&unit, area);
                    self.units[crate::map::index(index)].houses[slot] = count;
                    counted += 1;
                }
            }
        }
        assert!(counted <= self.unit_count.saturating_mul(4), "four effects a unit at most");
        assert!(crate::map::index(self.unit_count) <= self.units.len(), "units of the table");
    }

    /// The beat's sixth pass for healing (`EEUnitAreaEffectList::Tick` 00664f83 calling
    /// `EEAEHealing::ApplyToUnit` 006636ad on the one healing effect each unit kept): a unit
    /// with hit points left, outside a cinematic (`DAT_00918ea0`), gains [`healed`] for the
    /// beat's 2000 ms, up to its class's maximum (stats `+0x144`, `SetHitPoints` 00616f30).
    fn apply_healing(&mut self) {
        let mut healed_count = 0u32;
        let mut at = 0;
        // Only the living were offered any.
        while let Some(index) = self.kept_from(at) {
            at = index + 1;
            let Some(rate) = self.units[crate::map::index(index)].healing.take() else { continue };
            let unit = self.units[crate::map::index(index)];
            if unit.hit_points == 0 || self.cinematic {
                continue;
            }
            let most = self.class_of(&unit).hit_points;
            let raised = unit.hit_points.saturating_add(healed(rate, AREA_MILLISECONDS_F32));
            self.units[crate::map::index(index)].hit_points = raised.min(most);
            healed_count += 1;
            assert!(self.units[crate::map::index(index)].healing.is_none(), "taken once");
        }
        assert!(healed_count <= self.unit_count, "at most one healing a unit");
    }

    /// Whether a calamity cast by `player` on tile `(x, y)` falls under a calamity immunity
    /// (`TileInAreaEffect_00663cba(3, …)` through `FUN_00663bc8` with its flag set): a living
    /// source's area of kind 3 whose shape holds the tile's corner `(x, y)` (the integers, as
    /// floats), its reach scaled as [`World::apply_areas`] scales it, and whose players do not
    /// take the caster in (`FUN_00664af7`: 1 the owner alone, so any other caster; 2 allies, so
    /// a caster the owner is at war with; 3 enemies, so a caster it is not; 4 everyone, so none).
    pub(crate) fn immune_at(&self, (x, y): (u16, u16), player: u8) -> bool {
        assert!(u32::from(x) < 512 && u32::from(y) < 512, "a tile of the largest map");
        self.region_covers(3, (f32::from(x), f32::from(y)), (player, true))
    }

    /// The scale of an area effect's reach (`EEAreaEffect::GetRadiusScale_0066409a`): its source
    /// unit's stats `+0x84` (the class's [`crate::classes::Reach`]) read afresh on every call,
    /// and 1 for an effect with no source (`+0x14` null).
    pub(crate) fn radius_scale(&self, source: Option<&crate::units::Unit>) -> f32 {
        let Some(source) = source else { return 1.0 };
        let scale = self.class_of(source).reach.0;
        assert!(scale.is_finite(), "a stat");
        assert!(scale >= 1.0, "a scale starts at 1 and only grows (slot 19 adds at least 1)");
        scale
    }

    /// An area effect's radius (`EEAreaEffect::GetRadius_0066497b`): the template's radius
    /// (`+0x2c`) times [`World::radius_scale`], left on the stack for the caller to store.
    pub(crate) fn effect_radius(
        &self,
        area: crate::effects::Area,
        source: Option<&crate::units::Unit>,
    ) -> X87 {
        assert!(area.radius.is_finite(), "a template radius");
        let radius = X87::load(area.radius) * self.radius_scale(source);
        assert!(
            area.radius < 0.0 || radius >= area.radius,
            "a scale of at least 1 never shrinks it"
        );
        radius
    }

    /// Whether `area` from `from` reaches `unit` (`EEAreaEffectTemplate::CoversUnit_00664b52`):
    /// the unit's object in its unit set, its owner among the players it covers
    /// (`AffectsPlayer_00664a89`: 1 the source's, 2 mutually non-hostile with it,
    /// `IsMutuallyNonHostile_00513b62`, so the source's own too, 3 another player the source's
    /// stance table holds hostile, 4 everyone), the unit finished (`+0x340`), and its point
    /// within the shape (`FUN_00664be9`): for a square, `|dx|` stored and `|dy|` unrounded, each
    /// at most the radius; for a circle, `GE2DPoint::DistanceTo` (`lle` 10001bd4: the squares'
    /// sum on the stack and its root, left unrounded) at most the radius.
    fn covers(
        &self,
        (from, area): (crate::units::Unit, crate::effects::Area),
        unit: &crate::units::Unit,
    ) -> bool {
        let inside = shape_holds(area.shape, area.radius, (from.x, from.y), (unit.x, unit.y));
        let players = self.affects(area.players, from.owner, unit.owner);
        let in_set = area.unit_set < 0 || self.rules.catalog.in_set(area.unit_set, unit.class);
        assert!(area.radius >= 0.0, "a reach");
        inside && players && in_set && !unit.foundation
    }
}

impl World<'_> {
    /// `EEAreaEffectTemplate::AffectsPlayer_00664a89`: whether an effect of `source`'s for the
    /// players `players` takes in `player`: 1 the source alone, 2 mutually non-hostile players,
    /// 3 those the source holds hostile, 4 everyone.
    fn affects(&self, players: i32, source: u8, player: u8) -> bool {
        let hostile = |a: u8, b: u8| a != b && self.at_war(a, b);
        assert!(usize::from(source) < crate::world::PLAYER_COUNT_MAX, "a player slot");
        assert!(usize::from(player) < crate::world::PLAYER_COUNT_MAX, "a player slot");
        match players {
            1 => player == source,
            2 => !hostile(source, player) && !hostile(player, source),
            3 => hostile(source, player),
            4 => true,
            _ => false,
        }
    }

    /// `EEAreaEffectTemplate::RejectsPlayer_00664af7`: whether an effect of `source`'s for the
    /// players `players` leaves `player` out: 1 anyone but the source, 2 a player the source
    /// holds hostile (the source's table alone, unlike [`World::affects`]), 3 one it does not,
    /// 4 nobody.
    fn rejects(&self, players: i32, source: u8, player: u8) -> bool {
        assert!(usize::from(source) < crate::world::PLAYER_COUNT_MAX, "a player slot");
        assert!(usize::from(player) < crate::world::PLAYER_COUNT_MAX, "a player slot");
        let friendly = source == player || !self.at_war(source, player);
        match players {
            1 => player != source,
            2 => !friendly,
            3 => friendly,
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use crate::effects::Area;
    use crate::world::tests::Fixture;
    use std::vec;

    /// A hero (the fixture's fighter given a military-hero morale effect of reach 3 and a
    /// morale of 5) gives an ally within reach a morale of 5, which halves 10 damage, and
    /// nothing to one beyond it; a healing effect of rate 2 gives a hurt ally 4 hit points on
    /// the 2000 ms beat (the 40th tick is the first, as in the original).
    #[test]
    fn heroes_lend_morale_and_healers_heal() {
        let mut fixture = Fixture::new();
        fixture.areas = vec![Area::default(); 4];
        let around = |kind, amount| Area {
            kind,
            shape: 2,
            players: 2,
            unit_set: -1,
            amount,
            radius: 3.0,
            range: 0,
        };
        (fixture.areas[1], fixture.areas[2]) = (around(6, 0), around(1, 2));
        fixture.areas[3] = around(4, 0);
        fixture.classes[1].area_effects = [1, 2, 3, 0];
        fixture.classes[1].hero_morale = 5.0;
        let mut world = fixture.world(4);
        let hero = world.spawn(1, 1, 5.5, 5.5, None).unwrap();
        let near = world.spawn(1, 2, 6.5, 5.5, Some(20)).unwrap();
        let far = world.spawn(1, 2, 8.5, 6.5, None).unwrap();
        // No beat before 2000 ms have passed: 39 steps apply nothing.
        for _ in 0..39 {
            world.step();
        }
        assert_eq!(world.unit(near).unwrap().morale, 0, "no beat yet");
        assert_eq!(world.unit(near).unwrap().hit_points, 20, "not healed yet");
        // The 40th tick is the beat, and its effects hold until the next.
        world.step();
        assert_eq!(world.unit(near).unwrap().morale, 5, "within reach");
        assert_eq!(world.unit(far).unwrap().morale, 0, "beyond it");
        assert_eq!(world.unit(hero).unwrap().morale, 5, "a hero covers itself");
        assert_eq!(super::under_morale(10, 5), 5, "half the damage");
        assert_eq!(world.unit(near).unwrap().hit_points, 24, "healed by 4");
        let shield = super::CONVERSION_IMMUNE;
        assert_eq!(world.unit(near).unwrap().shielded, shield, "shielded from conversion");
        assert_eq!(world.unit(far).unwrap().shielded, 0, "beyond the shield");
    }

    /// A blow asks the morale effect a unit keeps anew (006640ba through 006647db): a hero's is
    /// its stats' as they stand, and nothing once it has no hit points, though another hero of
    /// the same strength stands by: the first offered is the one kept (00664e0b).
    #[test]
    fn a_fallen_hero_lends_no_morale() {
        let mut fixture = Fixture::new();
        fixture.areas = vec![Area::default(); 2];
        fixture.areas[1] =
            Area { kind: 6, shape: 2, players: 2, unit_set: -1, amount: 0, radius: 3.0, range: 0 };
        fixture.classes[1].area_effects = [1, 0, 0, 0];
        fixture.classes[1].hero_morale = 5.0;
        let mut world = fixture.world(4);
        let heroes = [5.5, 6.5].map(|y| world.spawn(1, 1, 5.5, y, None).unwrap());
        let soldier = world.spawn(1, 2, 6.5, 5.5, None).unwrap();
        for _ in 0..40 {
            world.step();
        }
        let received =
            |world: &crate::world::World<'_>| world.morale_received(world.unit(soldier).unwrap());
        assert_eq!(received(&world), 5, "lent by a hero");
        let kept = world.unit(soldier).unwrap().morale_from;
        assert!(heroes.contains(&kept), "one of the two");
        let first = world.owner_list(1).find(|i| world.units()[*i as usize].class == 1);
        assert_eq!(world.units()[first.unwrap() as usize].id, kept, "the list's first");
        let at = world.index_of(kept).unwrap();
        world.unit_mut(at).hit_points = 0;
        world.kill(at);
        assert_eq!(received(&world), 0, "nothing from the fallen");
        for _ in 0..40 {
            world.step();
        }
        assert_eq!(received(&world), 5, "the other's from the next beat");
    }

    /// The effects listed at a beat stand until the next whatever becomes of their source
    /// (`RebuildAreaEffectRegionList_00663cff` holds the effects, 00663bc8 asks no hit points):
    /// a tile stays immune though its temple is gone.
    #[test]
    fn a_listed_effect_outlives_its_source() {
        let mut fixture = Fixture::new();
        fixture.players = 3;
        fixture.areas = vec![Area::default(); 2];
        fixture.areas[1] =
            Area { kind: 3, shape: 2, players: 1, unit_set: -1, amount: 0, radius: 3.0, range: 0 };
        fixture.classes[4].area_effects = [1, 0, 0, 0];
        let mut world = fixture.world(4);
        let temple = world.spawn(2, 4, 4.5, 4.5, None).unwrap();
        for _ in 0..40 {
            world.step();
        }
        assert!(world.immune_at((4, 4), 1), "under the temple's");
        let at = world.index_of(temple).unwrap();
        world.unit_mut(at).hit_points = 0;
        world.kill(at);
        world.unit_mut(at).corpse = 0;
        world.delete_queued();
        assert!(world.unit(temple).unwrap().deleted, "gone");
        assert!(world.immune_at((4, 4), 1), "its effect still listed");
        for _ in 0..40 {
            world.step();
        }
        assert!(!world.immune_at((4, 4), 1), "listed no more");
    }

    /// `CoversUnit_00664b52` with `AffectsPlayer_00664a89` and `FUN_00664be9`: a circle of
    /// radius 3 holds a unit 3 away and not one a hair past it (the root of the squares' sum,
    /// unrounded), a square holds a corner at (3, 3); a foundation is never covered; players 2
    /// takes in the source's own and a player neither side holds hostile, but not one that
    /// holds the source hostile while the source does not; players 3 takes only those the
    /// source holds hostile.
    #[test]
    fn the_template_covers_by_shape_players_and_finish() {
        let mut fixture = Fixture::new();
        fixture.players = 3;
        let mut world = fixture.world(4);
        let source = world.spawn(1, 1, 5.5, 5.5, None).unwrap();
        let from = *world.unit(source).unwrap();
        let at = |world: &mut crate::world::World<'_>, owner: u8, x: f32, y: f32| {
            let id = world.spawn(owner, 1, x, y, None).unwrap();
            *world.unit(id).unwrap()
        };
        let area =
            |shape, players| Area { shape, players, unit_set: -1, radius: 3.0, ..Area::default() };
        let edge = at(&mut world, 1, 8.5, 5.5);
        let past = at(&mut world, 1, f32::from_bits(8.5f32.to_bits() + 1), 5.5);
        let corner = at(&mut world, 1, 8.5, 8.5);
        assert!(world.covers((from, area(2, 4)), &edge), "3 away, within");
        assert!(!world.covers((from, area(2, 4)), &past), "a hair past");
        assert!(world.covers((from, area(1, 4)), &corner), "the square's corner");
        assert!(!world.covers((from, area(2, 4)), &corner), "outside the circle");
        let site = crate::units::Unit { foundation: true, ..edge };
        assert!(!world.covers((from, area(2, 4)), &site), "not yet finished");
        let other = at(&mut world, 2, 6.5, 5.5);
        world.set_war(1, 2, false);
        world.set_war(2, 1, false);
        assert!(world.covers((from, area(2, 2)), &edge), "its own player");
        assert!(world.covers((from, area(2, 2)), &other), "neither hostile");
        world.set_war(2, 1, true);
        world.set_war(1, 2, false);
        assert!(!world.covers((from, area(2, 2)), &other), "the other holds it hostile");
        assert!(!world.covers((from, area(2, 3)), &other), "the source does not");
        world.set_war(1, 2, true);
        assert!(world.covers((from, area(2, 3)), &other), "the source holds it hostile");
        assert!(!world.covers((from, area(2, 3)), &edge), "never its own");
    }

    /// The units a source asks stand with their kept tile from the floor of its centre less its
    /// widest reach to the floor of the centre plus it (006637b3): 5.5 and 3 ask tiles 2 to 8,
    /// so a large building whose centre the circle covers is not asked when its low corner lies
    /// before them, and a whole bound (6 and 3: 3 to 9) is taken at both ends.
    #[test]
    fn a_source_asks_the_tiles_its_reach_spans() {
        let at = (5.5, 5.5);
        assert!(super::asked(at, 3.0, (2, 8)), "both ends");
        assert!(!super::asked(at, 3.0, (1, 5)), "a corner before them");
        assert!(!super::asked(at, 3.0, (5, 9)), "a tile past them");
        assert!(super::asked((6.0, 6.0), 3.0, (3, 9)), "whole bounds");
        assert!(super::asked((1.5, 1.5), 3.0, (0, 0)), "over the map's edge");
        assert_eq!(super::floored(-1.5), -2, "down, not toward zero");
        assert_eq!(super::floored(2.5), 2, "rounded to the even 2, kept");
        assert_eq!(super::floored(3.5), 3, "rounded to the even 4, one taken off");
    }

    /// The beat falls where the original's accumulator reaches 2000 ms: ticks 39, 79, 119, and
    /// no other tick of the first 200, tick 0 included. `beat_due` takes the clock as the tick
    /// reads it, one tick ahead of the tick's number.
    #[test]
    fn the_beat_falls_every_fortieth_tick() {
        let due: vec::Vec<u32> = (0..200).filter(|t| super::beat_due(*t + 1)).collect();
        assert_eq!(due, [39, 79, 119, 159, 199]);
        assert!(!super::beat_due(0), "never before the first tick");
    }

    /// Morale's cut is the stored product rounded with ties to even: 5 points of 1 damage is
    /// 0.5, so nothing is cut (half up cut 1); 5 points of 10 is 5 either way. A hero of
    /// strength 2.5 gives 2, as `fistp` rounds it, where half up gave 3.
    #[test]
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "the old rule")]
    fn morale_rounds_ties_to_even() {
        let half_up = |damage: u32, morale: u8| {
            damage - (f32::from(morale) * 0.1 * damage as f32 + 0.5) as u32
        };
        assert_eq!(super::under_morale(1, 5), 1, "a tie to the even 0 cut");
        assert_eq!(half_up(1, 5), 0, "half up");
        assert_eq!(super::under_morale(10, 5), 5);
        assert_eq!(half_up(10, 5), 5, "agreeing off a tie");
        assert_eq!(super::hero_morale(2.5), 2, "a tie to even");
        assert_eq!((2.5f32 + 0.5) as u8, 3, "half up");
        assert_eq!(super::hero_morale(5.0), 5, "a whole strength either way");
    }

    /// `CanCast`'s tile tests (004a8952): an unexplored tile is refused; a temple's calamity
    /// immunity (kind 3, its owner alone) blocks another player's cast within its circle for a
    /// class that respects immunity, not its owner's, not past its reach, and never a class
    /// that ignores immunity.
    #[test]
    fn immunity_and_exploration_refuse_casts() {
        let mut fixture = Fixture::new();
        fixture.players = 3;
        fixture.areas = vec![Area::default(); 2];
        fixture.areas[1] =
            Area { kind: 3, shape: 2, players: 1, unit_set: -1, amount: 0, radius: 3.0, range: 0 };
        fixture.classes[4].area_effects = [1, 0, 0, 0];
        let mut world = fixture.world(12);
        world.set_war(1, 2, true);
        world.set_war(2, 1, true);
        world.spawn(2, 4, 4.5, 4.5, None).unwrap();
        world.set_sees_all(2, true);
        let early = crate::calamity::Class { respects_immunity: true, ..Default::default() };
        world.set_sees_all(1, true);
        assert!(world.cast_allowed(1, &early, (5, 5)), "not listed before the first beat");
        world.set_sees_all(1, false);
        for _ in 0..40 {
            world.step();
        }
        let respects =
            crate::calamity::Class { respects_immunity: true, ..crate::calamity::Class::default() };
        let ignores = crate::calamity::Class::default();
        assert!(!world.cast_allowed(1, &respects, (9, 9)), "unexplored");
        world.set_sees_all(1, true);
        assert!(world.cast_allowed(1, &respects, (9, 9)), "explored, out of reach");
        assert!(!world.cast_allowed(1, &respects, (5, 5)), "under the temple");
        assert!(world.cast_allowed(2, &respects, (5, 5)), "its owner's own cast");
        assert!(world.cast_allowed(1, &ignores, (5, 5)), "a class that ignores immunity");
    }

    /// `ApplyToUnit` 006636ad's arithmetic: 2000 ms at 0.001 times the rate, stored and rounded
    /// to even, below 2 made 1. A rate of 2 heals 4; 0 and -3 heal 1; at rate 1, 1500 ms
    /// (1.5) and 2500 ms (2.5) both round to the even 2.
    #[test]
    fn healing_rounds_as_the_original() {
        assert_eq!(super::healed(2, 2000.0), 4, "2000 × 0.001 × 2");
        assert_eq!(super::healed(0, 2000.0), 1, "nothing heals the least");
        assert_eq!(super::healed(-3, 2000.0), 1, "a signed compare");
        assert_eq!(super::healed(1, 1500.0), 2, "1.5 to the even 2");
        assert_eq!(super::healed(1, 2500.0), 2, "2.5 to the even 2, not 3");
        assert_eq!(super::healed(7, 2000.0), 14, "a whole product");
    }

    /// Two healers covering one hurt unit heal it once a beat, by the stronger rate (the unit
    /// keeps one healing effect, `KeepStrongest` 00664edb); the first offered wins a tie
    /// unsigned; a cinematic (`DAT_00918ea0`) holds every healing.
    #[test]
    fn healing_is_kept_once_and_held_in_a_cinematic() {
        assert_eq!(super::stronger_healing(None, 3), 3, "the first offered");
        assert_eq!(super::stronger_healing(Some(3), 5), 5, "a stronger replaces it");
        assert_eq!(super::stronger_healing(Some(5), 3), 5, "a weaker does not");
        assert_eq!(super::stronger_healing(Some(5), -1), -1, "unsigned: -1 is the strongest");
        let mut fixture = Fixture::new();
        fixture.areas = vec![Area::default(); 3];
        let heal = |amount| Area {
            kind: 1,
            shape: 2,
            players: 2,
            unit_set: -1,
            amount,
            radius: 3.0,
            range: 0,
        };
        (fixture.areas[1], fixture.areas[2]) = (heal(2), heal(3));
        fixture.classes[1].area_effects = [1, 2, 0, 0];
        let mut world = fixture.world(4);
        world.spawn(1, 1, 5.5, 5.5, None).unwrap();
        world.spawn(1, 1, 6.5, 5.5, None).unwrap();
        let hurt = world.spawn(1, 2, 6.0, 6.5, Some(20)).unwrap();
        for _ in 0..40 {
            world.step();
        }
        assert_eq!(world.unit(hurt).unwrap().hit_points, 26, "once, at rate 3: 6 points");
        world.cinematic = true;
        for _ in 0..40 {
            world.step();
        }
        assert_eq!(world.unit(hurt).unwrap().hit_points, 26, "not in a cinematic");
    }

    /// `GetRadiusScale_0066409a` reads the source's stats `+0x84`: 1 for a class at load, the
    /// template's reach unchanged; a source with a scale of 2 (one slot 19 bonus of under 1,
    /// raised to 1) covers a unit 5 away with a radius 3 template; 1 with no source.
    #[test]
    fn the_reach_scale_is_the_sources_stat() {
        let mut fixture = Fixture::new();
        fixture.areas = vec![Area::default(); 2];
        fixture.areas[1] =
            Area { kind: 2, shape: 2, players: 2, unit_set: -1, amount: 4, radius: 3.0, range: 0 };
        fixture.classes[1].area_effects = [1, 0, 0, 0];
        let area = fixture.areas[1];
        let mut world = fixture.world(4);
        let source = world.spawn(1, 1, 5.5, 5.5, None).unwrap();
        let far = world.spawn(1, 2, 10.5, 5.5, None).unwrap();
        let from = *world.unit(source).unwrap();
        assert_eq!(world.radius_scale(None), 1.0, "no source");
        assert_eq!(world.radius_scale(Some(&from)), 1.0, "at load");
        assert_eq!(world.effect_radius(area, Some(&from)).store(), 3.0, "unscaled");
        for _ in 0..40 {
            world.step();
        }
        assert_eq!(world.unit(far).unwrap().morale, 0, "5 away, past 3");
        world.stats_mut(1, 1).reach = crate::classes::Reach(2.0);
        let from = *world.unit(source).unwrap();
        assert_eq!(world.effect_radius(area, Some(&from)).store(), 6.0, "doubled");
        for _ in 0..40 {
            world.step();
        }
        assert_eq!(world.unit(far).unwrap().morale, 4, "within 6");
    }
}
