//! Where a place calamity may be cast (`notes/calamities.md` 3.1, 4.3, 4.4): the slot 19
//! placement tests a Cast command asks after `CanCast` (`FUN_004afb76`). Every place class has
//! its own; the earthquake's (004aa956) asks only for a tile of the map, as `CanCast` does.
//!
//! **The Resonator and the battle cries** (kinds 16 and 17, 004a9f0f) **and the famine**
//! (kind 8, 004aba7a) want their square on the map: `FUN_0051871b` with `(amount_1 + 1) / 2`
//! (class `+0x44` and `+0x3c`, unsigned). **Teleport** (004ac6e9) refuses a tile whose lowest
//! corner (`RTSTile+0x10`, 004ac74e) is below 0, then wants a margin of 2.
//!
//! **The hurricane** (`EECCHurricane::CanPlaceAt` 004ab328): a water-only class (byte 0xcd)
//! wants the tile's lowest corner (`RTSTile+0x10`) below 0; the storm's reach must lie on the
//! map (`FUN_0051871b` with the class's `+0x40`, record `amount_6`, read from the init at
//! 004aaeeb: 5 for both storms); and no living storm (objects 182 and 660, by object id
//! whatever the class spawns) may stand within 1.5 × the spawned object's inner collision
//! sphere of the tile's centre (`FindUnitsInCircle_00635f39`).
//!
//! `FUN_0051871b(map, x, y, s)` is a margin test, not passability: with
//! `d = floor(sqrt(2s²) + 0.5)` (the half-diagonal of a square of half-side `s`, rounded), the
//! four tiles `(x ± d, y)` and `(x, y ± d)` must exist, that is lie inside the map's diamond.
//! For the storms' 5, `d` is 7.
//!
//! **The volcano** (`EECCVolcano::CanPlaceAt` 004adeea): every tile of its object's square
//! footprint, `size / 2` before the cast tile on each axis, must exist, lie on none of the
//! diamond's edge lines (`Map::edge_line`), and hold no object that would stay in the way of the
//! volcano laid for the caster's player (`FUN_0063932e`: the tile's objects but trees, each
//! classed by `FUN_0062e5d2` with its ordered flag set, refusing on a 2, `crate::sites`).

use crate::calamity::Class;
use crate::sites::Obstacle;
use crate::units::Unit;
use crate::world::World;

/// The storms a hurricane may not be cast near (`004ab3e7`: object ids 0xb6 and 0x294), the
/// hurricane's and the anti-matter storm's units.
const STORM_OBJECTS: [u16; 2] = [0xb6, 0x294];
/// The factor on the storm's inner collision sphere (`DAT_00827584`).
const STORM_CLEARANCE: f32 = 1.5;
/// The most tiles a storm's map margin reaches (the record's `amount_6`, clamped).
const MARGIN_TILES_MAX: u32 = 64;
/// The half-side Teleport wants on the map (004ac709).
const TELEPORT_MARGIN: u32 = 2;
/// How far from a tile a unit whose footprint covers it may stand: half the largest footprint.
const FOOTPRINT_REACH: f32 = 9.0;

const _: () = assert!(STORM_OBJECTS[0] != STORM_OBJECTS[1], "two storms");
const _: () = assert!(MARGIN_TILES_MAX * MARGIN_TILES_MAX * 2 < 1 << 24, "exact in f32");

/// `FUN_0051871b`'s reach for a half-side of `tiles`: `floor(sqrt(2 · tiles²) + 0.5)`, the
/// root taken in double and stored as a float, the half added on the x87 stack, and the
/// rounded value stepped down when above the sum.
pub fn margin(tiles: u32) -> u32 {
    assert!(tiles <= MARGIN_TILES_MAX, "a bounded margin");
    let square = f64::from(tiles * tiles);
    #[allow(clippy::cast_possible_truncation, reason = "the original stores the root as float")]
    let root = crate::scalar::sqrt_double(square + square) as f32;
    // The float plus 0.5 is exact in double; its floor is what the round-and-step gives.
    let sum = f64::from(root) + 0.5;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "under 100")]
    let reach = sum as u32;
    assert!(f64::from(reach) <= sum && sum < f64::from(reach) + 1.0, "the floor");
    assert!(reach >= tiles, "the half-diagonal is at least the half-side");
    reach
}

impl World<'_> {
    /// Whether `class`'s slot 19 accepts `tile` for a cast by `player` (the module's notes):
    /// the hurricane's and the volcano's tests, the margins of Teleport and the classes with a
    /// square, every tile of the map for the earthquake.
    pub(crate) fn calamity_place_fits(&self, player: u8, class: &Class, tile: (u16, u16)) -> bool {
        assert!(class.kind != 0, "a class the port runs");
        assert!(!class.on_unit(), "a place calamity");
        match class.kind {
            crate::calamity::KIND_HURRICANE => self.hurricane_fits(class, tile),
            crate::calamity::KIND_VOLCANO => self.volcano_fits(player, class, tile),
            crate::calamity::KIND_TELEPORT => {
                let (x, y) = (u32::from(tile.0), u32::from(tile.1));
                let dry = self.map.tile(x, y).is_some() && self.map.lowest(x, y) >= 0.0;
                dry && self.reach_on_map((x, y), margin(TELEPORT_MARGIN))
            }
            crate::calamity::KIND_AREA_EFFECT
            | crate::calamity::KIND_EXTRA_DAMAGE
            | crate::calamity::KIND_FAMINE => {
                let half = class.margin_tiles.min(MARGIN_TILES_MAX).div_ceil(2);
                self.reach_on_map((u32::from(tile.0), u32::from(tile.1)), margin(half))
            }
            _ => true,
        }
    }

    /// `CanCast` (004a8952) with no caster, as a scenario's calamity asks it (`EESMEffect::Execute`
    /// 005ad29b passes caster 0 and 1 for its fifth argument), then the class's slot 19
    /// (`CanCastAtPoint_004afb76`, `CanCastOnUnit_004afd31`). With no caster the player is 0 and
    /// neither the power nor the explored test is made: the tile must be on the map, a class
    /// that respects immunity is blocked (2) where an immunity area refuses player 0
    /// (`FUN_00663cba(3, x, y, 0)`), then a place class asks its slot 19 for the tile and a unit
    /// class needs `target` (an id) alive and of its set, as a cast on a unit
    /// does (`World::order_cast_on`). Whether the calamity may start.
    pub(crate) fn trigger_cast_allowed(
        &self,
        class: &Class,
        tile: (u32, u32),
        target: Option<u32>,
    ) -> bool {
        assert!(class.kind != 0, "a class the port runs");
        let side = self.map.side();
        let (Ok(x), Ok(y)) = (u16::try_from(tile.0), u16::try_from(tile.1)) else { return false };
        if tile.0 >= side || tile.1 >= side || self.map.tile(tile.0, tile.1).is_none() {
            return false;
        }
        if class.respects_immunity && self.immune_at((x, y), 0) {
            return false;
        }
        if !class.on_unit() {
            return self.calamity_place_fits(0, class, (x, y));
        }
        let victim = target.and_then(|id| self.unit(id));
        // With no caster, no unit is the caster.
        let fits = victim.is_some_and(|v| self.unit_power_fits(class, u32::MAX, v));
        assert!(!fits || victim.is_some(), "a unit calamity needs its unit");
        assert!(x < 512 && y < 512, "a tile of the largest map");
        fits
    }

    /// `EECCHurricane::CanPlaceAt` (004ab328).
    fn hurricane_fits(&self, class: &Class, tile: (u16, u16)) -> bool {
        let (x, y) = (u32::from(tile.0), u32::from(tile.1));
        let Some(_) = self.map.tile(x, y) else { return false };
        if class.water_only && self.map.lowest(x, y) >= 0.0 {
            return false;
        }
        if !self.reach_on_map((x, y), margin(class.margin_tiles.min(MARGIN_TILES_MAX))) {
            return false;
        }
        let object = usize::try_from(class.object).ok();
        let sphere = object
            .and_then(|o| self.rules.classes.get(o))
            .map_or(0.0, |c| c.inner_collision_sphere.clamp(0.0, 64.0));
        let centre = (f32::from(tile.0) + 0.5, f32::from(tile.1) + 0.5);
        let mut found = [0u32; crate::regions::FOUND_MAX];
        let count = self.units_in_circle(centre, sphere * STORM_CLEARANCE, &mut found);
        let storm_near = found[..count].iter().any(|index| {
            let unit = &self.units[crate::map::index(*index)];
            unit.hit_points > 0 && STORM_OBJECTS.contains(&unit.class)
        });
        assert!(count <= crate::regions::FOUND_MAX, "a bounded search");
        assert!(sphere >= 0.0, "a radius");
        !storm_near
    }

    /// `FUN_0051871b`: the tiles `reach` away from `tile` along both axes, both ways, exist.
    fn reach_on_map(&self, (x, y): (u32, u32), reach: u32) -> bool {
        let exists = |x: Option<u32>, y: Option<u32>| {
            x.zip(y).is_some_and(|(x, y)| self.map.tile(x, y).is_some())
        };
        let on = exists(x.checked_sub(reach), Some(y))
            && exists(x.checked_add(reach), Some(y))
            && exists(Some(x), y.checked_sub(reach))
            && exists(Some(x), y.checked_add(reach));
        assert!(!on || self.map.tile(x, y).is_some() || reach == 0, "the diamond is convex");
        assert!(reach <= 2 * MARGIN_TILES_MAX, "a bounded reach");
        on
    }

    /// `EECCVolcano::CanPlaceAt` (004adeea): the footprint's tiles, x outer and y inner.
    fn volcano_fits(&self, player: u8, class: &Class, tile: (u16, u16)) -> bool {
        let Some(object) = u16::try_from(class.object).ok() else { return false };
        let Some(volcano) = self.rules.classes.get(usize::from(object)) else { return false };
        let size = i64::from(volcano.tile_size.clamp(1, 16));
        let first = (i64::from(tile.0) - size / 2, i64::from(tile.1) - size / 2);
        for x in first.0..first.0 + size {
            for y in first.1..first.1 + size {
                let (Ok(x), Ok(y)) = (u32::try_from(x), u32::try_from(y)) else { return false };
                if !self.volcano_tile((x, y), (player, object)) {
                    return false;
                }
            }
        }
        assert!(size >= 1, "at least one tile");
        assert!(first.0 >= 0 && first.1 >= 0, "every tile was on the map");
        true
    }

    /// Whether tile `(x, y)` exists, lies on no edge line and holds nothing that stays in the
    /// way of the volcano's object `placing` laid for `player`.
    fn volcano_tile(&self, (x, y): (u32, u32), (player, placing): (u8, u16)) -> bool {
        let fits = self.map.tile(x, y).is_some()
            && !self.map.edge_line(x, y)
            && !self.tile_holds_stayer((x, y), (player, placing));
        assert!(!fits || x < self.map.side(), "a tile of the map");
        assert!(!fits || y < self.map.side(), "a tile of the map");
        fits
    }

    /// The same for the Volcano's own object, as its ghost asks (`crate::ghost_sites`).
    pub(crate) fn volcano_tile_fits(&self, tile: (u32, u32), player: u8) -> bool {
        assert!(usize::from(player) < crate::world::PLAYER_COUNT_MAX, "a player slot");
        assert!(tile.0 < 1 << 16 && tile.1 < 1 << 16, "a tile");
        self.volcano_tile(tile, (player, crate::ghost_sites::VOLCANO_OBJECT))
    }

    /// `FUN_0063932e(player, placing, tile)`: whether an object on `tile` other than a tree
    /// stays in the way of `placing` laid by `player`, classed with the ordered flag.
    fn tile_holds_stayer(&self, (x, y): (u32, u32), (player, placing): (u8, u16)) -> bool {
        let mut stays = false;
        #[allow(clippy::cast_precision_loss, reason = "a tile of the map")]
        let center = (x as f32 + 0.5, y as f32 + 0.5);
        self.each_near(crate::lookup::around(center, FOOTPRINT_REACH), &mut |_, unit: &Unit| {
            if stays || !unit.x.is_finite() || !unit.y.is_finite() {
                return;
            }
            let class = self.class_of(unit);
            let size = class.tile_size.clamp(1, 16);
            let (low_x, low_y) = unit.corner(size);
            let covers = (low_x..low_x + size).contains(&x) && (low_y..low_y + size).contains(&y);
            // A tree (class `+0x619`) is passed over.
            let tree = class.resource_type == 3;
            stays =
                covers && !tree && self.obstacle(unit, (player, placing), true) == Obstacle::Stays;
        });
        assert!(usize::from(player) < crate::world::PLAYER_COUNT_MAX, "a player slot");
        assert!(x < 1 << 16 && y < 1 << 16, "a tile");
        stays
    }
}

#[cfg(test)]
mod tests {
    use super::margin;
    use crate::calamity::{Class, KIND_EARTHQUAKE, KIND_HURRICANE, KIND_VOLCANO};
    use crate::world::tests::Fixture;

    /// `FUN_0051871b`'s reach is the rounded half-diagonal: 7 for the storms' 5, and
    /// `floor(1.414 + 0.5)` = 1, `floor(2.83 + 0.5)` = 3 for small ones.
    #[test]
    fn margins_are_rounded_half_diagonals() {
        assert_eq!(margin(0), 0);
        assert_eq!(margin(1), 1);
        assert_eq!(margin(2), 3);
        assert_eq!(margin(5), 7);
        assert_eq!(margin(64), 91);
    }

    /// A hurricane on a sea map: accepted at the centre; refused where the tile seven to its
    /// west is off the diamond; refused within 1.5 × the storm's inner sphere (2 tiles, so 3)
    /// of a living storm (object 182), but not of a dead one or one 4 tiles off; on land, a
    /// water-only class is refused while one that is not is accepted. An earthquake takes any
    /// tile of the map.
    #[test]
    fn hurricanes_want_open_water_away_from_storms() {
        let mut fixture = Fixture::sized(16);
        fixture.players = 3;
        fixture.shape(|_, _| -1.0);
        let storm = 0xb6;
        fixture.classes.resize(storm + 1, crate::classes::Class::default());
        fixture.classes[storm] = crate::classes::Class {
            present: true,
            hit_points: 100,
            inner_collision_sphere: 2.0,
            ..fixture.classes[1]
        };
        let class = Class {
            kind: KIND_HURRICANE,
            water_only: true,
            margin_tiles: 5,
            object: i32::try_from(storm).unwrap(),
            ..Class::default()
        };
        let mut world = fixture.world(3);
        assert!(world.calamity_place_fits(1, &class, (16, 16)), "open water");
        let edge = (0..32u16)
            .find(|x| {
                let x = u32::from(*x);
                world.map.tile(x, 16).is_some() && world.map.tile(x.wrapping_sub(7), 16).is_none()
            })
            .unwrap();
        assert!(!world.calamity_place_fits(1, &class, (edge, 16)), "its reach off the map");
        let near = world.spawn(1, u16::try_from(storm).unwrap(), 18.5, 16.5, None).unwrap();
        assert!(!world.calamity_place_fits(1, &class, (16, 16)), "a storm 2 tiles off");
        let index = world.index_of(near).unwrap();
        world.units[crate::map::index(index)].hit_points = 0;
        assert!(world.calamity_place_fits(1, &class, (16, 16)), "a spent storm");
        world.spawn(2, u16::try_from(storm).unwrap(), 20.5, 16.5, None).unwrap();
        assert!(world.calamity_place_fits(1, &class, (16, 16)), "a storm 4 tiles off");
        let mut dry = Fixture::sized(16);
        let world = dry.world(3);
        assert!(!world.calamity_place_fits(1, &class, (16, 16)), "land");
        let anywhere = Class { water_only: false, ..class };
        assert!(world.calamity_place_fits(1, &anywhere, (16, 16)), "land for a storm");
        let quake = Class { kind: KIND_EARTHQUAKE, ..Class::default() };
        assert!(world.calamity_place_fits(1, &quake, (16, 16)), "a tile of the map will do");
    }

    /// The classes whose only test is a margin (004a9f0f, 004aba7a): a square of `amount_1` tiles,
    /// half of it rounded up, so 3 and 4 want `margin(2)`, 3 tiles, each way. Teleport (004ac6e9)
    /// wants the same 3 and dry land under it. Each is accepted at the centre, refused where the
    /// tile 3 to the west is off the map and accepted one tile further in.
    #[test]
    fn powers_want_their_square_on_the_map() {
        let mut fixture = Fixture::sized(16);
        let mut world = fixture.world(3);
        let first = (0..32u16).find(|x| world.map.tile(u32::from(*x), 16).is_some()).unwrap();
        let of = |kind, margin_tiles| Class { kind, margin_tiles, ..Class::default() };
        let squares = [
            of(crate::calamity::KIND_FAMINE, 3),
            of(crate::calamity::KIND_AREA_EFFECT, 4),
            of(crate::calamity::KIND_EXTRA_DAMAGE, 4),
            of(crate::calamity::KIND_TELEPORT, 0),
        ];
        for class in &squares {
            assert!(world.calamity_place_fits(1, class, (16, 16)), "kind {}", class.kind);
            assert!(!world.calamity_place_fits(1, class, (first + 2, 16)), "kind {}", class.kind);
            assert!(world.calamity_place_fits(1, class, (first + 3, 16)), "kind {}", class.kind);
        }
        let wide = of(crate::calamity::KIND_FAMINE, 5);
        assert!(!world.calamity_place_fits(1, &wide, (first + 3, 16)), "margin(3) is 4");
        assert!(world.map_mut().set_class(16, 16, crate::map::TILE_CLASS_DEEP_WATER));
        assert!(world.calamity_place_fits(1, &squares[3], (16, 16)), "the height decides");
        let mut fixture = Fixture::sized(16);
        fixture.shape(|_, _| -1.0);
        let sea = fixture.world(3);
        assert!(!sea.calamity_place_fits(1, &squares[3], (16, 16)), "no teleport to the sea");
        assert!(sea.calamity_place_fits(1, &squares[0], (16, 16)), "famine takes water");
    }

    /// A volcano (here a three-tile object, the fixture's town center) is refused on a
    /// footprint holding an enemy's town center, which stays, but not one holding a citizen,
    /// which moves; and refused where its footprint reaches the diamond's edge line, accepted
    /// two tiles further in.
    #[test]
    fn volcanoes_want_a_clear_footprint_off_the_edges() {
        let mut fixture = Fixture::sized(16);
        fixture.players = 3;
        let class = Class { kind: KIND_VOLCANO, object: 4, ..Class::default() };
        let mut world = fixture.world(3);
        assert_eq!(world.rules.classes[4].tile_size, 3, "a three-tile footprint");
        assert!(world.calamity_place_fits(1, &class, (16, 16)), "clear ground");
        world.spawn(2, 2, 17.5, 16.5, None).unwrap();
        assert!(world.calamity_place_fits(1, &class, (16, 16)), "a citizen moves aside");
        world.spawn(2, 4, 17.5, 17.5, None).unwrap();
        assert!(!world.calamity_place_fits(1, &class, (16, 16)), "a town center stays");
        let first = (0..32u32).find(|x| world.map.tile(*x, 8).is_some()).unwrap();
        assert!(world.map.edge_line(first, 8), "the row starts on an edge line");
        let at = u16::try_from(first + 1).unwrap();
        assert!(!world.calamity_place_fits(1, &class, (at, 8)), "on the edge line");
        assert!(world.calamity_place_fits(1, &class, (at + 2, 8)), "inside it");
    }
}
