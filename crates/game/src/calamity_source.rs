//! Where a calamity comes from (`EECCLeprosy::GetSourceLocation` 004ab59a, `notes/calamities.md`
//! 10): its caster's position when it has one (the instance's `+0x48`, the body's transformation
//! `+0x13c`, `+0x14c`, `+0x15c`), else its own point (`+0x14`, `+0x18`, `+0x1c`). Only the
//! presentation reads it: the Resonator's `Begin` (004a98ed) tests the source's tile for water
//! before it places its graphic, and the famine's tile graphics (`DrawTileGraphics_004ab812`)
//! are laid from it.
//!
//! The point's height (`+0x1c`) is the cast's: a place's is its tile's lowest corner
//! (`StartCalamityAtTile_004a8e46` takes the tile's `+0x10`), a unit's 0
//! (`EEUnitCalamityClass::CreateCalamity` 004afca6). A hurricane's point follows its storm on
//! the ground, its height kept.

use crate::calamity::Calamity;
use crate::world::World;

impl World<'_> {
    /// `calamity`'s source (`GetSourceLocation` 004ab59a): its caster's position, alive or
    /// dead, while the caster is in the world, else the calamity's point at the cast's height.
    pub fn calamity_source(&self, calamity: &Calamity) -> [f32; 3] {
        let caster = (calamity.caster != u32::MAX).then(|| self.unit(calamity.caster)).flatten();
        let source = match caster {
            Some(unit) => [unit.x, unit.y, unit.z],
            None => [calamity.x, calamity.y, self.calamity_point_height(calamity)],
        };
        assert!(source.iter().all(|v| v.is_finite()), "a point");
        assert!(caster.is_none() || calamity.caster != u32::MAX, "only a cast has a caster");
        source
    }

    /// The height of `calamity`'s own point (`+0x1c`): 0 for a calamity cast on a unit, else
    /// the lowest corner of the tile it was cast on.
    pub(crate) fn calamity_point_height(&self, calamity: &Calamity) -> f32 {
        let on_unit =
            self.calamity_class(calamity.class).is_some_and(|c| c.kind != 0 && c.on_unit());
        let side = self.map.side();
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "tested")]
        let tile = (calamity.x >= 0.0 && calamity.y >= 0.0)
            .then_some((calamity.x as u32, calamity.y as u32))
            .filter(|(x, y)| *x < side && *y < side);
        let height = match tile {
            Some((x, y)) if !on_unit => self.map.lowest(x, y),
            _ => 0.0,
        };
        assert!(height.is_finite(), "a height");
        assert!(!on_unit || height == 0.0, "a unit's calamity stands at 0");
        height
    }
}

#[cfg(test)]
mod tests {
    use crate::calamity::Calamity;
    use crate::world::tests::Fixture;

    /// A calamity with a caster comes from where the caster stands, one without from its own
    /// point, at its tile's lowest corner (0 on the fixture's flat map).
    #[test]
    fn a_source_is_the_caster_or_the_point() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(1);
        let caster = world.spawn(1, 1, 3.5, 4.5, None).unwrap();
        let cast = Calamity { caster, x: 9.5, y: 2.5, ..Calamity::default() };
        let unit = world.unit(caster).copied().unwrap();
        assert_eq!(world.calamity_source(&cast), [3.5, 4.5, unit.z], "the caster's position");
        let uncast = Calamity { caster: u32::MAX, ..cast };
        assert_eq!(world.calamity_source(&uncast), [9.5, 2.5, 0.0], "its own point");
        let gone = Calamity { caster: caster + 1000, ..cast };
        assert_eq!(world.calamity_source(&gone), [9.5, 2.5, 0.0], "a caster not in the world");
    }
}
