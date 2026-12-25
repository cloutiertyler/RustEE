//! Morale from buildings (`EEAEMoraleFromBuildings`, area-effect kind 5, `notes/combat.md`
//! 4.5.2): the morale such an effect gives is the number of its owner's finished Houses in its
//! reach, held to the template's most plus the game variant's bonus.
//!
//! The effect keeps that number (`+0x24`) and counts again only when it is marked dirty: when
//! made (006641ca), and when its owner gains or loses a House or its reach is upgraded
//! (`EEPlayer::SuggestRecomputeAllAreaEffects_0055c00e` from `OnUnitGained` 00555ce7, which
//! `SetConstructionFinished_005eff65` calls for a finished site, `OnUnitKilled` 0055c397 and
//! upgrade stat 0x13). The count is redone on the next 2000 ms beat, where the fourth pass moves
//! every effect to its unit and calls `RecountBuildings` (00664214, slot 17, through
//! `EEUnitAreaEffectList::MoveAndUpdate` 00664f3d). Every change to what is counted marks the
//! effect, and its sources are buildings that do not move, so counting afresh on every beat
//! gives the same number, which is what the port does, with one exception.
//!
//! **An effect asked too soon** **[the original's fault, reproduced]**: a computer player's
//! density of a town (`GetDensity` 004882ec) marks the town's effect and counts it there and
//! then, at the point the effect holds. One not yet moved by a beat still holds the (0, 0) it
//! was made at (00664826), so it counts the Houses at the map's corner, commonly none, and is no
//! longer dirty: the town lends no morale until its owner gains or loses a House or it is asked
//! again. Every effect is made anew as a game loads, so a resumed game's computer players do
//! this at their first think ([`World::ask_houses`], `Unit::houses_held`).
//!
//! The second pass, which offers the
//! effects, comes before the fourth, so a beat offers, and judges the strongest by, the count the
//! last beat kept (`Unit::houses`, 0 for an effect not yet counted); but a unit keeps the effect,
//! not the number, and a blow reads the count as the fourth pass left it (006640ba, 00664202).
//!
//! The count (00664214 with `CollectBuildingsInRect_006643a1` and `FUN_0066453f`, or
//! `CollectBuildingsInRadius_006645b5` and `FUN_00664753`): with `t` the source's tile (its
//! centre truncated) and `R` its reach (template radius times the class's scale, stored as
//! `f32` and rounded with ties to even), the tiles `t - R ..= t + R` when the centre lies
//! strictly inside the middle half of its tile on both axes (0.25 and 0.75, `DAT_00825450`,
//! `DAT_008257b0`), else `t - R ..= t + R - 1`. A House counts when it belongs to the source's
//! player, is object 0x25, has hit points, is finished (`+0x340`) and its footprint's low corner
//! lies in those tiles; for a circle (shape other than 1) that corner's squared integer distance
//! to `t` must also be at most the reach squared (unrounded reach, product stored as `f32`). Each
//! House counts once. No draws are made.

use crate::scalar::X87;
use crate::units::Unit;
use crate::world::World;

/// The House (object 0x25), the only building morale counts (`FUN_0066453f`).
pub const HOUSE: u16 = 0x25;
/// The centre's band inside its tile that widens the square by one tile on the high side.
const MIDDLE_LOW: f32 = 0.25;
const MIDDLE_HIGH: f32 = 0.75;
const _: () = assert!(MIDDLE_LOW < MIDDLE_HIGH, "a band");

/// Inclusive tile ranges, `((x_low, x_high), (y_low, y_high))`.
pub type Tiles = ((i32, i32), (i32, i32));

/// The tiles a morale-from-buildings effect at `center` with reach `radius` searches:
/// `((x_low, x_high), (y_low, y_high))`, inclusive, with the source's tile (00664214).
pub fn search_tiles(center: (f32, f32), radius: X87) -> (Tiles, (i32, i32)) {
    assert!(center.0 >= 0.0 && center.1 >= 0.0, "a place on the map");
    // `_ftol` truncates the centre to its tile; the reach is stored, then `fistp`.
    let tile = (X87::load(center.0).truncate(), X87::load(center.1).truncate());
    let reach = X87::load(radius.store()).round();
    // `fild t; fsubr x; fstp dword` for x, and `fld y; fisub t` left on the stack for y.
    let fraction_x = (center.0 - X87::load_double(f64::from(tile.0))).store();
    let fraction_y = X87::load(center.1) - X87::load_double(f64::from(tile.1));
    let middle = fraction_x > MIDDLE_LOW
        && fraction_x < MIDDLE_HIGH
        && fraction_y > MIDDLE_LOW
        && fraction_y < MIDDLE_HIGH;
    let high = if middle { reach } else { reach - 1 };
    let tiles = ((tile.0 - reach, tile.0 + high), (tile.1 - reach, tile.1 + high));
    assert!(tiles.0.0 <= tile.0 || reach < 0, "the low edge at or below the tile");
    assert!(tiles.1.1 - tiles.1.0 == tiles.0.1 - tiles.0.0, "a square");
    (tiles, tile)
}

impl World<'_> {
    /// The morale that unit `source`'s morale-from-buildings effect `area` gives on this beat:
    /// its Houses in reach, held to `0..=most` with `most` the template's `+0x3c` plus the
    /// variant's bonus (00664214, slot 19 00664202), then to morale's range by its reader.
    pub(crate) fn building_morale_count(&self, source: &Unit, area: crate::effects::Area) -> u8 {
        assert_eq!(area.kind, 5, "morale from buildings");
        let most = area.range.saturating_add(self.variant.building_morale_bonus);
        // `GetRadius_0066497b`: the template's radius times the class's scale (`stats+0x84`).
        let radius = self.effect_radius(area, Some(source));
        let (tiles, tile) = search_tiles((source.x, source.y), radius);
        // The circle compares with the unrounded reach squared, stored (`fld st0; fmul; fstp`).
        let squared = (radius * radius).store();
        let mut count = 0i32;
        let around = crate::lookup::around((source.x, source.y), radius.store().max(0.0) + 18.0);
        self.each_near(around, &mut |_, unit| {
            let counted = unit.alive
                && !unit.held
                && !unit.foundation
                && unit.hit_points > 0
                && unit.class == HOUSE
                && unit.owner == source.owner;
            if counted && self.house_in_reach(unit, (tiles, tile), (area.shape, squared)) {
                count += 1;
            }
        });
        let held = if count.min(most) < 0 { 0 } else { count.min(most) };
        let morale = held.min(most).clamp(0, i32::from(crate::areas::MORALE_MAX));
        assert!(count >= 0, "a count");
        assert!(held <= most.max(0), "held to the most");
        u8::try_from(morale).expect("clamped to morale's range")
    }

    /// The count of `town`'s effect in `slot` as a computer player asks for it (`GetDensity`
    /// 004882ec: slot 15 marks it, slot 17 counts, slot 19 answers), where the effect stands:
    /// at the town, or at (0, 0) before its first beat, a count it then keeps (see the module's
    /// note).
    pub(crate) fn ask_houses(&mut self, town: u32, slot: u8, area: crate::effects::Area) -> u8 {
        assert!(slot < 4, "an effect slot");
        let mut source = self.units[crate::map::index(town)];
        if !source.houses_placed {
            (source.x, source.y) = (0.0, 0.0);
        }
        let count = self.building_morale_count(&source, area);
        let unit = &mut self.units[crate::map::index(town)];
        unit.houses[usize::from(slot)] = count;
        if unit.houses_placed {
            unit.houses_held &= !(1 << slot);
        } else {
            unit.houses_held |= 1 << slot;
        }
        assert!(count <= crate::areas::MORALE_MAX, "a morale");
        count
    }

    /// Marks every effect of `player`'s units to count again on its next beat
    /// (`SuggestRecomputeAllAreaEffects_0055c00e`).
    pub(crate) fn mark_houses(&mut self, player: u8) {
        assert!(usize::from(player) < crate::world::PLAYER_COUNT_MAX, "a player slot");
        let count = crate::map::index(self.unit_count);
        assert!(count <= self.units.len(), "units of the table");
        for unit in self.units[..count].iter_mut().filter(|unit| unit.owner == player) {
            unit.houses_held = 0;
        }
    }

    /// Whether `house`'s footprint corner lies in `tiles` and, for a circle, within the reach
    /// of the source's `tile` (`FUN_0066457a`, `FUN_0066478e` with `FUN_0041210d`).
    fn house_in_reach(
        &self,
        house: &Unit,
        (tiles, tile): (Tiles, (i32, i32)),
        (shape, squared): (i32, f32),
    ) -> bool {
        let side = self.class_of(house).tile_size.clamp(1, 16);
        let (x, y) = house.corner(side);
        let corner = (i32::try_from(x).expect("on the map"), i32::try_from(y).expect("on the map"));
        let inside = (tiles.0.0..=tiles.0.1).contains(&corner.0)
            && (tiles.1.0..=tiles.1.1).contains(&corner.1);
        // The square's own test is that the footprint overlaps the tiles, which a corner inside
        // them already gives.
        let near = shape == 1 || {
            let (dx, dy) = (tile.0 - corner.0, tile.1 - corner.1);
            X87::load_double(f64::from(dx * dx)) + X87::load_double(f64::from(dy * dy)) <= squared
        };
        assert!(corner.0 >= 0 && corner.1 >= 0, "a tile on the map");
        assert!(!inside || corner.0 + 16 > tiles.0.0, "the footprint overlaps the tiles");
        inside && near
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::{HOUSE, search_tiles};
    use crate::effects::Area;
    use crate::scalar::X87;
    use crate::world::tests::Fixture;
    use std::vec;

    /// The square widens on the high side only when the centre lies strictly between a quarter
    /// and three quarters of its tile on both axes (00664214): a centre at 10.5 searches
    /// 7..=13 with a reach of 3, one at 10.0 or 10.75 searches 7..=12; a reach of 2.5 rounds to
    /// 2 (ties to even) and 3.5 to 4.
    #[test]
    fn the_square_follows_the_centre() {
        let reach = X87::load(3.0);
        assert_eq!(search_tiles((10.5, 10.5), reach), (((7, 13), (7, 13)), (10, 10)));
        assert_eq!(search_tiles((10.0, 10.5), reach), (((7, 12), (7, 12)), (10, 10)));
        assert_eq!(search_tiles((10.5, 10.75), reach).0, ((7, 12), (7, 12)));
        assert_eq!(search_tiles((10.5, 10.25), reach).0, ((7, 12), (7, 12)));
        assert_eq!(search_tiles((10.5, 10.5), X87::load(2.5)).0, ((8, 12), (8, 12)));
        assert_eq!(search_tiles((10.5, 10.5), X87::load(3.5)).0, ((6, 14), (6, 14)));
    }

    /// A town centre (the fixture's class 4) with a kind-5 effect of most 2 and reach 3 gives
    /// morale equal to its player's finished Houses in reach: none at first, one with a House
    /// beside it, two with a second, still two with a third (the most), none for a foundation,
    /// another player's House or one out of reach; a circle drops a House in the square's
    /// corner. The variant's bonus raises the most.
    #[test]
    fn morale_counts_finished_houses_in_reach() {
        let mut fixture = Fixture::sized(32);
        fixture.players = 3;
        fixture.classes.resize(usize::from(HOUSE) + 1, crate::classes::Class::default());
        fixture.classes[usize::from(HOUSE)] = fixture.classes[4];
        fixture.classes[usize::from(HOUSE)].tile_size = 1;
        fixture.areas = vec![Area::default(); 2];
        fixture.areas[1] =
            Area { kind: 5, shape: 1, players: 1, unit_set: -1, amount: 0, radius: 3.0, range: 2 };
        fixture.classes[4].area_effects = [1, 0, 0, 0];
        let mut world = fixture.world(4);
        let town = world.spawn(1, 4, 32.5, 32.5, None).unwrap();
        let area = world.rules.catalog.areas[1];
        let morale = |world: &crate::world::World<'_>| {
            world.building_morale_count(world.unit(town).unwrap(), area)
        };
        assert_eq!(morale(&world), 0, "no Houses");
        world.spawn(1, HOUSE, 34.5, 32.5, None).unwrap();
        assert_eq!(morale(&world), 1, "one House");
        world.spawn(2, HOUSE, 31.5, 34.5, None).unwrap();
        world.spawn(1, HOUSE, 38.5, 32.5, None).unwrap();
        assert_eq!(morale(&world), 1, "another's House and one out of reach do not count");
        world.spawn(1, HOUSE, 35.5, 35.5, None).unwrap();
        assert_eq!(morale(&world), 2, "a House in the square's corner");
        let mut circle = area;
        circle.shape = 2;
        assert_eq!(world.building_morale_count(world.unit(town).unwrap(), circle), 1, "a circle");
        world.spawn(1, HOUSE, 30.5, 30.5, None).unwrap();
        assert_eq!(morale(&world), 2, "held to the most");
        world.variant.building_morale_bonus = 2;
        assert_eq!(morale(&world), 3, "the bonus raises the most");
    }

    /// A unit keeps the effect it is offered, whose count the same beat's fourth pass makes
    /// (`MoveAndUpdate` 00664f3d after the offers of 005ec018) and a blow reads (006640ba,
    /// 00664202): a town centre with a House beside it gives its own player's soldier that
    /// House's morale from the first beat, though it was offered while it counted none.
    #[test]
    fn the_count_of_the_beat_is_the_one_kept() {
        let mut fixture = Fixture::sized(32);
        fixture.classes.resize(usize::from(HOUSE) + 1, crate::classes::Class::default());
        fixture.classes[usize::from(HOUSE)] = fixture.classes[4];
        fixture.classes[usize::from(HOUSE)].tile_size = 1;
        fixture.areas = vec![Area::default(); 2];
        fixture.areas[1] =
            Area { kind: 5, shape: 1, players: 1, unit_set: -1, amount: 0, radius: 3.0, range: 2 };
        fixture.classes[4].area_effects = [1, 0, 0, 0];
        let mut world = fixture.world(4);
        let town = world.spawn(1, 4, 32.5, 32.5, None).unwrap();
        world.spawn(1, HOUSE, 34.5, 32.5, None).unwrap();
        let soldier = world.spawn(1, 2, 33.5, 33.5, None).unwrap();
        for _ in 0..40 {
            world.step();
        }
        assert_eq!(world.unit(soldier).unwrap().morale, 1, "as counted after the offers");
        assert_eq!(world.unit(town).unwrap().houses[0], 1, "counted after the offers");
        for _ in 0..40 {
            world.step();
        }
        assert_eq!(world.unit(soldier).unwrap().morale, 1, "the same on the next beat");
    }

    /// A computer player that asks a town's count before the effect's first beat leaves it
    /// counting the Houses at the map's corner (NeoEE resuming a port save: a Town Center with a
    /// House beside it lent no morale); the beats keep that count until its owner gains a
    /// House, or until it is asked again where the beat has moved it.
    #[test]
    fn a_count_asked_before_the_first_beat_is_kept() {
        let mut fixture = Fixture::sized(32);
        fixture.players = 3;
        fixture.classes.resize(usize::from(HOUSE) + 1, crate::classes::Class::default());
        fixture.classes[usize::from(HOUSE)] = fixture.classes[4];
        fixture.classes[usize::from(HOUSE)].tile_size = 1;
        fixture.areas = vec![Area::default(); 2];
        fixture.areas[1] =
            Area { kind: 5, shape: 1, players: 1, unit_set: -1, amount: 0, radius: 3.0, range: 2 };
        fixture.classes[4].area_effects = [1, 0, 0, 0];
        for asked_again in [false, true] {
            let mut world = fixture.world(4);
            let town = world.spawn(1, 4, 32.5, 32.5, None).unwrap();
            let house = world.spawn(1, HOUSE, 34.5, 32.5, None).unwrap();
            let (at, area) = (world.index_of(town).unwrap(), world.rules.catalog.areas[1]);
            assert_eq!(world.ask_houses(at, 0, area), 0, "none at the corner");
            for _ in 0..80 {
                world.step();
            }
            assert_eq!(world.unit(town).unwrap().houses[0], 0, "two beats keep it");
            let other = world.index_of(house).unwrap();
            world.mark_houses(2);
            assert_ne!(world.unit(town).unwrap().houses_held, 0, "another player's House");
            if asked_again {
                assert_eq!(world.ask_houses(at, 0, area), 1, "counted where it stands");
            } else {
                world.keeper_gained(other);
                for _ in 0..40 {
                    world.step();
                }
            }
            assert_eq!(world.unit(town).unwrap().houses[0], 1, "the House counts now");
        }
    }
}
