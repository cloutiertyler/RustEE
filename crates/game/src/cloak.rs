//! Cloaking (`notes/combat.md` 4.5.1): units that enemies cannot see until one comes close.
//!
//! A unit is cloaked (`u+0x339`) when its class is (`dbobjects+0x37d`, `class+0x60e`: the
//! Sharpshooter, the Sniper and the Shock Trooper), set by `EEComplexUnit::Reset` (005ecd26), or
//! while a cloaking area effect covers it (kind 8, the Mech Poseidon's "Cloaking Rng 2"): the
//! effect's slot 1 (0066353e) cloaks it as it is offered, and the next beat's first pass
//! (`ClearAreaEffects_005e948a`, slot 0x38: 00663565) gives it back its class's cloak. Clearing
//! the cloak clears hidden too (`SetCloaked` 006635b6). A kill (005ed43f) empties the effects
//! received without that slot (005ed6b4 to 005ed6cb), so a body keeps the cloak it fell under,
//! and stays hidden, until it is deleted.
//!
//! Every update of a cloaked unit with hit points (`FUN_00625842` from each class's
//! `UpdateUnit`, after the reload and target-scan countdowns, before the animation) decides
//! whether it is hidden (`u+0x33a`, `FUN_006240d8`): hidden, unless another unit on the map
//! with hit points stands within its class's reveal radius (`class+0x590`; with a cloaking
//! effect received, the larger of that and the effect's range) plus half a tile, belonging to
//! another player than the world's, of a unit class that detects (not 9, 11, 12 or 20:
//! `class+0x620`), and of a player its owner is at war with. A hidden unit is invisible to
//! every player at war with its owner, by the viewer's stance toward the owner
//! (`IsUnitVisibleToPlayer_00631b64`: `viewer+0x9e4 + 4·owner`): target scans pass it over and an
//! attacker loses it. No draws are made. `FUN_00631a70` asks the other way round (the owner's
//! stance toward the viewer, `owner+0x9e4 + 4·viewer`), but only ever for the local player's
//! view (its six callers pass `DAT_00918374[DAT_00918e84]`), so the simulation never reads it.
//!
//! Then the update fades the unit's opacity (`u+0x218`, read only by the draw:
//! `ComputeObjectDrawOpacity_005044d7`) toward 0.6 while hidden and toward 1 otherwise, by
//! 0.4 / 750 a game millisecond (three quarters of a second from one end to the other). Not
//! here: the notice to the local player's view when the unit appears or vanishes
//! (`FUN_00515d68`).

use crate::scalar::X87;
use crate::units::Unit;
use crate::world::World;

/// Unit classes (`class+0x4b4`) whose units never reveal a cloaked unit: the class
/// constructor sets `class+0x620` for them (0061c35b).
pub const UNDETECTING_UNIT_CLASSES: [i32; 4] = [9, 11, 12, 20];
/// The half tile added to the reveal radius (`DAT_00824ad0`).
const REVEAL_MARGIN: f32 = 0.5;
/// The opacities a cloaked unit fades toward: seen (`DAT_00832080`) and hidden (`DAT_00832084`).
pub const SEEN_OPACITY: f32 = 1.0;
pub const HIDDEN_OPACITY: f32 = 0.6;
/// The fade's rate: 1 / 750 a millisecond (`_DAT_009424ac`, `fld1; fdiv 750.0` stored by the
/// static initializer at 0061c2bb) times the span 1 − 0.6 (`_DAT_009424a8`, 0061c2cf), each
/// stored as an `f32`.
const FADE_PER_MILLISECOND: f32 = 1.0 / 750.0;
const FADE_SPAN: f32 = SEEN_OPACITY - HIDDEN_OPACITY;
const _: () = assert!(HIDDEN_OPACITY < SEEN_OPACITY, "hiding fades the unit");

impl World<'_> {
    /// Gives unit `index` back its class's cloak at the beat (`EEAECloaking` slot 14,
    /// 00663565, through `SetCloaked` 006635b6): uncloaked, it is no longer hidden.
    pub(crate) fn uncloak(&mut self, index: u32) {
        let unit = self.units[crate::map::index(index)];
        let cloaked = self.class_of(&unit).cloaked;
        let restored = &mut self.units[crate::map::index(index)];
        restored.cloaked = cloaked;
        restored.hidden &= cloaked;
        assert!(restored.cloaked || !restored.hidden, "only the cloaked hide");
        assert_eq!(restored.id, unit.id, "the same unit");
    }

    /// A cloaked unit's update (`FUN_00625842`, `FUN_006240d8`): hidden unless an enemy that
    /// detects stands within its reveal radius. One taken off the map before or in this very turn
    /// still has it, since it leaves the active list only as the next tick starts: nobody is near
    /// the place off the map it is tested at (-10000), so it goes aboard hidden, and comes down so
    /// until its next turn.
    pub(crate) fn cloak_turn(&mut self, index: u32) {
        let unit = &self.units[crate::map::index(index)];
        if !unit.cloaked {
            return;
        }
        if unit.hit_points > 0 {
            self.hide_or_reveal(index);
        }
        self.fade(index);
    }

    /// Fades a cloaked unit's opacity after its hidden test (`FUN_00625842`, read from the
    /// disassembly): toward 0.6 when hidden, else toward 1, by the tick's game milliseconds
    /// (`+0x98`) times the rate and the span, the step and the sum kept unrounded on the stack
    /// and compared there with the end, which it does not pass.
    fn fade(&mut self, index: u32) {
        let unit = &self.units[crate::map::index(index)];
        let (hidden, cloaked) = (unit.hidden, unit.cloaked);
        let step = X87::load(self.step.milliseconds) * FADE_PER_MILLISECOND * FADE_SPAN;
        let mut opacity = X87::load(unit.opacity);
        if hidden {
            if opacity > HIDDEN_OPACITY {
                opacity = opacity - step;
            }
            if opacity < HIDDEN_OPACITY {
                opacity = X87::load(HIDDEN_OPACITY);
            }
        } else {
            if opacity < SEEN_OPACITY {
                opacity = step + opacity;
            }
            if opacity > SEEN_OPACITY {
                opacity = X87::load(SEEN_OPACITY);
            }
        }
        let faded = opacity.store();
        self.units[crate::map::index(index)].opacity = faded;
        assert!(cloaked, "only a cloaked unit fades");
        assert!(faded <= SEEN_OPACITY, "never past opaque");
    }

    /// The hidden test of a cloaked unit with hit points (`FUN_006240d8`), which asks nothing of
    /// whether it is on the map. The units looked at are those `FindUnitsInCircle_00635f39` lists
    /// ([`World::units_in_circle`]), so one whose object tile lies outside the circle's square is
    /// passed over: a building's is its low corner's, so one toward the map's origin can have its
    /// middle in reach and reveal nothing.
    fn hide_or_reveal(&mut self, index: u32) {
        let unit = &self.units[crate::map::index(index)];
        let class = self.class_of(unit);
        let mut radius = class.reveal_radius;
        // A cloaking effect received answers event 3 with its range (`EEAECloaking` slot 12,
        // 0066354c), and the larger reach wins.
        if unit.shielded & crate::areas::CLOAK_RECEIVED != 0 {
            radius = radius.max(i32::from(unit.cloak_range));
        }
        #[allow(clippy::cast_precision_loss, reason = "a radius under 65 tiles")]
        let reach = radius as f32 + REVEAL_MARGIN;
        // The port keeps a passenger where its holder stands, the original at -10000.
        let mut found = [0u32; crate::regions::FOUND_MAX];
        let near =
            if unit.held { 0 } else { self.units_in_circle((unit.x, unit.y), reach, &mut found) };
        let revealed = found[..near].iter().any(|other| {
            *other != index && self.reveals(unit, &self.units[crate::map::index(*other)])
        });
        self.units[crate::map::index(index)].hidden = !revealed;
        assert!(reach >= REVEAL_MARGIN, "never less than half a tile");
        assert!(self.units[crate::map::index(index)].cloaked, "still cloaked");
    }

    /// Whether `near` would reveal the cloaked `unit` from within reach: on the map with hit
    /// points, another player's (not the world's), of a class that detects, and an enemy of
    /// the unit's owner.
    fn reveals(&self, unit: &Unit, near: &Unit) -> bool {
        if !near.alive || near.held || near.hit_points == 0 || near.owner == 0 {
            return false;
        }
        let detects = !UNDETECTING_UNIT_CLASSES.contains(&self.class_of(near).unit_class);
        let enemy = near.owner != unit.owner && self.at_war(unit.owner, near.owner);
        detects && enemy
    }

    /// Whether `unit` is hidden from `viewer` (the first test of
    /// `IsUnitVisibleToPlayer_00631b64`): cloaked and hidden, another player's, and of a player
    /// the viewer is at war with.
    pub fn hidden_from(&self, unit: &Unit, viewer: u8) -> bool {
        let hidden = unit.cloaked && unit.hidden;
        // A unit converted under a received cloak keeps the hidden byte without the cloak
        // (`crate::transfer`), so both are read, as the original reads both.
        assert!(usize::from(viewer) < crate::world::PLAYER_COUNT_MAX, "a player");
        hidden && unit.owner != viewer && self.at_war(viewer, unit.owner)
    }
}

#[cfg(test)]
mod tests {
    use crate::effects::Area;
    use crate::world::tests::Fixture;
    extern crate std;
    use std::vec;

    /// A cloaked class's unit (the fixture's fighter, class 1, given a reveal radius of 4)
    /// hides once it updates with no enemy near, and an enemy scanner does not take it as a
    /// target; an enemy walking within 4.5 tiles reveals it on its next update. Two runs of the
    /// same steps give the same checksum.
    #[test]
    fn cloaked_units_hide_until_an_enemy_comes_near() {
        let run = || {
            let mut fixture = Fixture::new();
            fixture.players = 3;
            fixture.classes[1].cloaked = true;
            fixture.classes[1].reveal_radius = 4;
            let mut world = fixture.world(4);
            world.set_war(1, 2, true);
            world.set_war(2, 1, true);
            let sniper = world.spawn(1, 1, 5.5, 5.5, None).unwrap();
            assert!(world.unit(sniper).unwrap().cloaked, "cloaked from its class");
            assert!(!world.unit(sniper).unwrap().hidden, "not hidden before it updates");
            for _ in 0..3 {
                world.step();
            }
            assert!(world.unit(sniper).unwrap().hidden, "hidden with nobody near");
            let unit = *world.unit(sniper).unwrap();
            assert!(world.hidden_from(&unit, 2), "from the enemy");
            assert!(!world.hidden_from(&unit, 1), "never from its owner");
            let enemy = world.spawn(2, 2, 9.5, 5.5, None).unwrap();
            for _ in 0..3 {
                world.step();
            }
            assert!(!world.unit(sniper).unwrap().hidden, "revealed within 4.5 tiles");
            assert!(world.unit(enemy).is_some(), "the enemy stands");
            world.checksum()
        };
        assert_eq!(run(), run(), "the same steps, the same state");
    }

    /// A building reveals by where its low corner's tile lies as well as by its middle
    /// (`FUN_0063a57f` tests `+0x1c` and `+0x20` against the circle's square of tiles): 4.25
    /// tiles above a building's middle, in reach of its 4.5, a cloaked unit stays hidden, for
    /// the corner is below the square; as far below another it is revealed, and a soldier in
    /// the first building's place reveals it too **[NeoEE: fleet 513, tick 18,242]**.
    #[test]
    fn a_building_reveals_only_with_its_corner_in_the_square() {
        let hidden = |class: u16, up: bool| {
            let mut fixture = Fixture::sized(32);
            fixture.players = 3;
            fixture.classes[1].cloaked = true;
            fixture.classes[1].reveal_radius = 4;
            // Its corner lies two tiles from its middle.
            fixture.classes[4].tile_size = 4;
            let mut world = fixture.world(4);
            world.set_war(1, 2, true);
            let y = if up { 36.25 } else { 27.75 };
            let sniper = world.spawn(1, 1, 32.0, y, None).unwrap();
            let near = world.spawn(2, class, 32.0, 32.0, None).unwrap();
            let index = world.index_of(sniper).unwrap();
            world.cloak_turn(index);
            assert!(world.unit(near).unwrap().hit_points > 0, "it stands");
            world.unit(sniper).unwrap().hidden
        };
        assert!(hidden(4, true), "the corner is out of the square");
        assert!(!hidden(4, false), "the corner is in it");
        assert!(!hidden(2, true), "a soldier's tile is its own");
    }

    /// A hidden unit is hidden from a viewer by the viewer's stance toward its owner
    /// (`IsUnitVisibleToPlayer_00631b64` reads `viewer+0x9e4 + 4·owner`), not the owner's
    /// toward the viewer, which only the local view's `FUN_00631a70` reads: with player 2 at
    /// war with player 1 and player 1 at war with player 3, each one way, player 1's hidden
    /// unit is hidden from 2 and not from 3.
    #[test]
    fn hiding_follows_the_viewers_stance() {
        let mut fixture = Fixture::new();
        fixture.players = 4;
        fixture.classes[1].cloaked = true;
        let mut world = fixture.world(4);
        for (player, other, war) in [(2, 1, true), (1, 2, false), (1, 3, true), (3, 1, false)] {
            world.set_war(player, other, war);
        }
        let sniper = world.spawn(1, 1, 5.5, 5.5, None).unwrap();
        let unit = crate::units::Unit { hidden: true, ..*world.unit(sniper).unwrap() };
        assert!(unit.cloaked, "cloaked from its class");
        assert!(world.at_war(2, 1) && !world.at_war(1, 2), "2 toward 1 only");
        assert!(world.at_war(1, 3) && !world.at_war(3, 1), "1 toward 3 only");
        assert!(world.hidden_from(&unit, 2), "2 is at war with the owner");
        assert!(!world.hidden_from(&unit, 3), "3 is not, whatever the owner's stance");
    }

    /// A cloaked unit's opacity (`FUN_00625842`): it starts at 0; hidden on its first update,
    /// it goes straight to 0.6; revealed, it rises by 0.4 / 750 a millisecond, 50 ms a tick,
    /// so in 15 ticks to 1 and no further; hidden again it falls back to 0.6, never below.
    #[test]
    fn a_cloaked_unit_fades_as_it_hides() {
        let mut fixture = Fixture::new();
        fixture.players = 3;
        fixture.classes[1].cloaked = true;
        fixture.classes[1].reveal_radius = 4;
        let mut world = fixture.world(4);
        world.set_war(1, 2, true);
        world.set_war(2, 1, true);
        let sniper = world.spawn(1, 1, 5.5, 5.5, None).unwrap();
        assert_eq!(world.unit(sniper).unwrap().opacity, 0.0, "reset to 0");
        for _ in 0..3 {
            world.step();
        }
        assert!(world.unit(sniper).unwrap().hidden, "hidden with nobody near");
        assert_eq!(world.unit(sniper).unwrap().opacity, super::HIDDEN_OPACITY, "hidden");
        let enemy = world.spawn(2, 2, 9.5, 5.5, None).unwrap();
        world.step();
        let step = 50.0 * (1.0f32 / 750.0) * 0.4;
        let risen = world.unit(sniper).unwrap().opacity;
        assert!((risen - (0.6 + step)).abs() < 1.0e-6, "a step up: {risen}");
        for _ in 0..20 {
            world.step();
        }
        assert_eq!(world.unit(sniper).unwrap().opacity, super::SEEN_OPACITY, "opaque at most");
        let at = world.index_of(enemy).unwrap();
        world.units[crate::map::index(at)].hit_points = 0;
        world.kill(at);
        for _ in 0..40 {
            world.step();
        }
        assert_eq!(world.unit(sniper).unwrap().opacity, super::HIDDEN_OPACITY, "faded back");
    }

    /// A cloaked unit an enemy reveals is taken off the map: the turn it still has that tick
    /// hides it and fades it one step, as if nobody were near (`FUN_006240d8` at -10000), and,
    /// off the active list from the next tick on, it stays so (rich 962: hidden, 0.96, aboard).
    #[test]
    fn a_revealed_unit_goes_aboard_hidden() {
        let mut fixture = Fixture::new();
        fixture.players = 3;
        fixture.classes[1].cloaked = true;
        fixture.classes[1].reveal_radius = 4;
        let mut world = fixture.world(4);
        world.set_war(1, 2, true);
        let sniper = world.spawn(1, 1, 5.5, 5.5, None).unwrap();
        world.spawn(2, 2, 7.5, 5.5, None).unwrap();
        for _ in 0..3 {
            world.step();
        }
        assert!(!world.unit(sniper).unwrap().hidden, "an enemy is near");
        let at = world.index_of(sniper).unwrap();
        world.units[crate::map::index(at)].opacity = super::SEEN_OPACITY;
        world.take_off_map(at, (5.5, 5.5));
        world.cloak_turn(at);
        let aboard = *world.unit(sniper).unwrap();
        assert!(aboard.hidden, "nobody is near where it is tested");
        assert!(aboard.opacity < super::SEEN_OPACITY, "one step");
        for _ in 0..5 {
            world.step();
        }
        let after = *world.unit(sniper).unwrap();
        assert!(after.held && after.hidden, "still aboard");
        assert_eq!(after.opacity, aboard.opacity, "no more turns");
    }

    /// A cloaking effect (kind 8, range 2, reach 3) cloaks an ally beside its source on the
    /// 2000 ms beat and records its range; when the source dies, the next beat gives the ally
    /// back its class's cloak (none), which clears hidden too.
    #[test]
    fn a_cloaking_effect_cloaks_until_the_next_beat() {
        let mut fixture = Fixture::new();
        fixture.areas = vec![Area::default(); 2];
        fixture.areas[1] =
            Area { kind: 8, shape: 2, players: 2, unit_set: -1, amount: 0, radius: 3.0, range: 2 };
        fixture.classes[1].area_effects = [1, 0, 0, 0];
        let mut world = fixture.world(4);
        let source = world.spawn(1, 1, 5.5, 5.5, None).unwrap();
        let ally = world.spawn(1, 2, 6.5, 5.5, None).unwrap();
        for _ in 0..40 {
            world.step();
        }
        let covered = *world.unit(ally).unwrap();
        assert!(covered.cloaked, "cloaked by the effect");
        assert_eq!(covered.cloak_range, 2, "its range");
        world.step();
        assert!(world.unit(ally).unwrap().hidden, "hidden with no enemy near");
        let at = world.index_of(source).unwrap();
        world.units[crate::map::index(at)].hit_points = 0;
        world.kill(at);
        for _ in 0..40 {
            world.step();
        }
        let after = *world.unit(ally).unwrap();
        assert!(!after.cloaked && !after.hidden, "its class's cloak again");
        assert_eq!(after.cloak_range, 0, "nothing received");
    }

    /// A unit killed under a cloaking effect keeps its cloak and stays hidden (`Kill` 005ed43f
    /// empties the effects received at 005ed6c3 and calls no slot 14, and 006240d8 decides
    /// nothing without hit points): the beats after leave it so, with its source living or not,
    /// and an enemy at war sees it no more than it did alive. NeoEE has it in the battle of
    /// seed 16, theme 11: a cannon fallen at tick 4842 is still hidden at tick 4884.
    #[test]
    fn a_body_keeps_the_cloak_it_fell_under() {
        let mut fixture = Fixture::new();
        fixture.players = 3;
        fixture.areas = vec![Area::default(); 2];
        fixture.areas[1] =
            Area { kind: 8, shape: 2, players: 2, unit_set: -1, amount: 0, radius: 3.0, range: 2 };
        fixture.classes[1].area_effects = [1, 0, 0, 0];
        let mut world = fixture.world(4);
        world.set_war(1, 2, true);
        world.set_war(2, 1, true);
        world.spawn(1, 1, 5.5, 5.5, None).unwrap();
        let ally = world.spawn(1, 2, 6.5, 5.5, None).unwrap();
        for _ in 0..41 {
            world.step();
        }
        assert!(world.unit(ally).unwrap().hidden, "hidden while it lives");
        let at = world.index_of(ally).unwrap();
        world.units[crate::map::index(at)].hit_points = 0;
        world.kill(at);
        for _ in 0..45 {
            world.step();
        }
        let body = *world.unit(ally).expect("its body lies there");
        assert!(!body.alive, "fallen");
        assert!(body.cloaked && body.hidden, "still under the cloak a beat later");
        assert_eq!((body.shielded, body.cloak_range), (0, 0), "nothing received");
        assert!(world.hidden_from(&body, 2), "from the enemy");
        assert!(!world.hidden_from(&body, 1), "not from its owner");
    }
}
