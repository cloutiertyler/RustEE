//! Game kinds 2 and 3 (`EESMEffect::Execute` 005ad29b; `notes/triggers.md` 4.5): a calamity and
//! a graphic effect, at an area or on an object's units. Both read the effect's own area
//! (`+0x12c`), object (`+0x130`) and the flag that picks the area (`+0x192`), and both draw from
//! the synchronized generator at an area, so both are simulated, not left to the view.
//!
//! **The calamity (kind 2)** [sure, read with the disassembly, 005ad6f0 to 005adcf5]. Its class
//! is the effect's `+0x128`, or one drawn in 1..22 when that is 0; a class the game lacks does
//! nothing. Every start is tested first with `CanCast` and no caster
//! ([`World::trigger_cast_allowed`]), and starts with no caster for player 0
//! ([`World::trigger_calamity`]). By the class's target kind:
//! - **A place** (kind 2): with the flag, an area whose anchor is set and not negative lists its
//!   tiles (`GetTiles`), shuffles them (`RandomShuffle_0042f21c`, a draw for each tile after
//!   the first) and starts one calamity at the first, when it passes; without the flag, the
//!   object is resolved (`EESMObject::Resolve`, its draws) and each of its units, in the
//!   list's order, gets its own calamity at its tile (`+0x1c`, `+0x20`) when that tile passes.
//! - **A unit** (kind 3): without the flag, each unit of the resolved object gets one on itself
//!   when its tile and itself pass; with the flag, the area's tiles are walked in order (no
//!   shuffle), and every unit on each tile's list not yet struck gets one when it passes, tested
//!   at the list's *first* tile, not its own (`[ebp − 0xc]` index 0 at 005adad1, as built).
//!
//! **The graphic effect (kind 3)**: the graphic effect at `+0x128` must be one the game loads
//! (`crate::graphic_effects`). With the flag and a placed area, its tiles are listed and, unless
//! the effect is rain or snow (`FUN_004fbd2a` covers the whole area), shuffled the same way for
//! the first tile, where the effect is drawn; without the flag the object is resolved, its
//! units each showing the effect. What is drawn is the view's, which reads where each was made
//! (`crate::shown_graphics`); the draws and the resolution are the simulation's.

use super::{Area, Effect, Triggers};
use crate::calamity::Class;
use crate::shown_graphics::Place;
use crate::world::World;

impl Triggers<'_> {
    /// Game kind 2: the calamity (the module's notes).
    pub(super) fn trigger_calamity(&mut self, effect: &Effect, world: &mut World<'_>) {
        let calamity =
            if effect.calamity == 0 { world.random_integer(1, 22) } else { effect.calamity };
        assert!(effect.calamity != 0 || (1..=22).contains(&calamity), "drawn in 1..22");
        let Ok(position) = u8::try_from(calamity) else { return };
        // A record the port does not run holds kind 0 **[port]**.
        let Some(class) = world.calamity_class(position).copied().filter(|c| c.kind != 0) else {
            return;
        };
        if class.on_unit() {
            self.calamity_on_units(effect, world, (position, &class));
        } else {
            self.calamity_at_place(effect, world, (position, &class));
        }
    }

    /// The effect's area, when it has one whose anchor is set and not negative
    /// (`IsPointUnset_005aa1aa`, `IsPointNegative_005aa1bf`).
    fn placed_area(&self, effect: &Effect) -> Option<Area> {
        let area = self.storage.areas.get(crate::map::index(effect.game_area)).copied()?;
        let placed = !area.unset() && !area.negative();
        assert!(!placed || area.anchor_x >= 0, "a placed anchor");
        placed.then_some(area)
    }

    /// The effect's object resolved, when it has one: how many units it lists in the scratch
    /// (none when it does not hold).
    fn resolve_game_object(&mut self, effect: &Effect, world: &mut World<'_>) -> Option<u32> {
        self.storage.objects.get(crate::map::index(effect.game_object))?;
        let (holds, listed) = self.resolve(effect.game_object, world);
        assert!(holds || listed == 0, "an object that does not hold lists nothing");
        Some(listed)
    }

    /// A place calamity: one at the shuffled area's first tile, or one at each unit's tile.
    fn calamity_at_place(&mut self, effect: &Effect, world: &mut World<'_>, class: (u8, &Class)) {
        let (position, found) = class;
        assert!(!found.on_unit(), "a place calamity");
        if effect.game_at_area {
            if self.placed_area(effect).is_none() {
                return;
            }
            let count = self.list_area_tiles(effect.game_area, world);
            self.shuffle_tiles(count, world);
            if count == 0 {
                return;
            }
            let (x, y) = self.listed_tile(0);
            let (Ok(x), Ok(y)) = (u32::try_from(x), u32::try_from(y)) else { return };
            if world.trigger_cast_allowed(found, (x, y), None) {
                world.trigger_calamity(position, (x, y), None);
            }
            return;
        }
        let Some(listed) = self.resolve_game_object(effect, world) else { return };
        for at in 0..listed {
            let slot = self.storage.scratch[crate::map::index(at)];
            let Some(tile) = anchor_tile(world, slot) else { continue };
            if world.trigger_cast_allowed(found, tile, None) {
                world.trigger_calamity(position, tile, None);
            }
        }
        assert!(crate::map::index(listed) <= self.storage.scratch.len(), "a listed object");
    }

    /// A unit calamity: one on each of the object's units, or on each unit standing on the
    /// area's tiles, once each.
    fn calamity_on_units(&mut self, effect: &Effect, world: &mut World<'_>, class: (u8, &Class)) {
        let (position, found) = class;
        assert!(found.on_unit(), "a unit calamity");
        if !effect.game_at_area {
            let Some(listed) = self.resolve_game_object(effect, world) else { return };
            for at in 0..listed {
                let slot = self.storage.scratch[crate::map::index(at)];
                let Some(tile) = anchor_tile(world, slot) else { continue };
                let id = world.units()[crate::map::index(slot)].id;
                if world.trigger_cast_allowed(found, tile, Some(id)) {
                    world.trigger_calamity(position, tile, Some(id));
                }
            }
            return;
        }
        if self.placed_area(effect).is_none() {
            return;
        }
        let count = self.list_area_tiles(effect.game_area, world);
        if count == 0 {
            return;
        }
        let first = self.listed_tile(0);
        let (Ok(x), Ok(y)) = (u32::try_from(first.0), u32::try_from(first.1)) else { return };
        // The units struck so far, in the scratch, which no object resolution uses here.
        let mut struck = 0usize;
        let mut on_tile = crate::lookup::tile_units();
        for at in 0..count {
            let (tx, ty) = self.listed_tile(at);
            let (Ok(tx), Ok(ty)) = (u32::try_from(tx), u32::try_from(ty)) else { continue };
            let listed = world.listed_on((tx, ty), &mut on_tile);
            for slot in &on_tile[..listed] {
                let id = world.units()[crate::map::index(*slot)].id;
                if self.storage.scratch[..struck].contains(&id)
                    || struck == self.storage.scratch.len()
                {
                    continue;
                }
                if world.trigger_cast_allowed(found, (x, y), Some(id)) {
                    world.trigger_calamity(position, (x, y), Some(id));
                    self.storage.scratch[struck] = id;
                    struck += 1;
                }
            }
        }
        assert!(struck <= self.storage.scratch.len(), "within the scratch");
    }

    /// Game kind 3: the graphic effect's draws and resolution (the module's notes).
    pub(super) fn graphic_effect(&mut self, effect: &Effect, world: &mut World<'_>) {
        use crate::graphic_effects::{RAIN, SNOW, type_at};
        let Some(kind) = type_at(world.rules.catalog.graphic_effects, effect.calamity) else {
            return;
        };
        if effect.game_at_area {
            if self.placed_area(effect).is_none() {
                return;
            }
            let count = self.list_area_tiles(effect.game_area, world);
            let place = if kind == RAIN || kind == SNOW {
                self.listed_box(count)
            } else {
                self.shuffle_tiles(count, world);
                self.first_tile(count)
            };
            if let Some(place) = place {
                world.show_graphic(effect.calamity, place);
            }
        } else if let Some(listed) = self.resolve_game_object(effect, world) {
            let slots = &self.storage.scratch[..crate::map::index(listed)];
            for (at, slot) in slots.iter().enumerate() {
                let id = world.units()[crate::map::index(*slot)].id;
                let next = slots.get(at + 1).map(|n| world.units()[crate::map::index(*n)].id);
                world.show_graphic(effect.calamity, Place::Unit { id, next });
            }
        }
        assert!(kind != crate::graphic_effects::NONE, "a loaded effect");
    }

    /// The box of the first `count` listed tiles, for a storm's view; `None` for none.
    fn listed_box(&self, count: u32) -> Option<Place> {
        let mut found: Option<Place> = None;
        for at in 0..count {
            let (x, y) = self.listed_tile(at);
            let (Ok(x), Ok(y)) = (u16::try_from(x), u16::try_from(y)) else { continue };
            found = Some(match found {
                Some(Place::Tiles { least, greatest, tiles }) => Place::Tiles {
                    least: (least.0.min(x), least.1.min(y)),
                    greatest: (greatest.0.max(x), greatest.1.max(y)),
                    tiles: tiles + 1,
                },
                _ => Place::Tiles { least: (x, y), greatest: (x, y), tiles: 1 },
            });
        }
        assert!(found.is_none() || count > 0, "a box of listed tiles");
        found
    }

    /// The first listed tile of `count`, if there is one.
    fn first_tile(&self, count: u32) -> Option<Place> {
        let (x, y) = if count == 0 { return None } else { self.listed_tile(0) };
        let place = u16::try_from(x).ok().zip(u16::try_from(y).ok());
        assert!(count > 0, "a listed tile");
        place.map(|(x, y)| Place::Tile { x, y })
    }
}

/// The tile of the unit in `slot` as its record keeps it (`+0x1c`, `+0x20`: its footprint's low
/// corner, [`World::unit_calamity_point`]); `None` for one off the map (held), whose tile no
/// test passes **[likely: the record keeps no map tile then]**, or deleted.
fn anchor_tile(world: &World<'_>, slot: u32) -> Option<(u32, u32)> {
    let unit = world.units()[crate::map::index(slot)];
    if unit.held || unit.deleted {
        return None;
    }
    let (x, y) = world.unit_calamity_point(&unit);
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "whole tiles")]
    let tile = (x as u32, y as u32);
    assert!(tile.0 < 512 && tile.1 < 512, "a tile of the largest map");
    Some(tile)
}
