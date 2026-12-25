//! The tests the interface asks of the world when it chooses the mouse pointer over a unit
//! (`PickHoverPointer_0065029e` and its helpers, `notes/interface.md` 7.5): whether a selected
//! unit may gather, attack, convert or heal the unit under the mouse. They read the world and
//! change nothing, so the pointer never reaches the checksum.

use crate::world::World;

/// What the cast mode hears of the point under the cursor (`CanSelectionCastAt_00401c47`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CastAnswer {
    /// 0: the cast may go.
    Allowed,
    /// 1: refused.
    Refused,
    /// 2: an area immune to powers covers the tile.
    Immune,
}

/// The unit class of gates (`class+0x4b4`).
const GATE: i32 = 25;

impl World<'_> {
    /// How much `player` knows of the ground `unit` stands on: the highest sight counter of its
    /// footprint's tiles on the map, 0 for none, 1 explored, 2 and more in sight. A unit is
    /// explored (`IsUnitExploredByPlayer_00631ab5`) or in sight (`IsUnitVisibleToPlayer_00631b64`)
    /// by any tile of its footprint, a gate in sight by any part's.
    pub fn ground_known(&self, player: u8, unit: &crate::units::Unit) -> u16 {
        let side = self.map.side();
        let known = |x: u32, y: u32| {
            if x < side && y < side { self.map.visibility(u32::from(player), x, y) } else { 0 }
        };
        let class = self.class_of(unit);
        let (x, y) = unit.tile();
        let own = known(x, y);
        if class.tile_size <= 1 && class.unit_class != GATE {
            return own;
        }
        // A gate's every part, an Airport's runway too (`ListFootprintTiles_00635629`).
        let mut most = 0;
        let stopped = self.any_footprint_tile(unit, |(x, y)| {
            most = most.max(known(x, y));
            false
        });
        assert!(!stopped, "every tile asked");
        // Being explored is asked of a gate's part by its own tile only.
        if class.tile_size <= 1 && most < 2 {
            most = own;
        }
        assert!(usize::from(player) < crate::world::PLAYER_COUNT_MAX, "a player slot");
        assert!(most <= 0xff, "a counter");
        most
    }

    /// Whether the power of tech `tech_id` may be cast at `tile`, or on `target` for a power
    /// cast on units, as the cast mode asks every frame (`CanSelectionCastAt_00401c47`): refused
    /// without the `caster` the mode began with; else the class's `CanCast` (slot 15, 004afb76
    /// or 004afd31 over 004a8952) for each of `player`'s selected units that may cast it
    /// (`UnitMayCast_005befcb`), in order, until one is allowed, and the last's answer when none
    /// is. A power on a unit reads the target's tile, not the cursor's.
    pub fn cast_answer(
        &self,
        player: u8,
        (caster, tech_id, selected): (u32, i32, &[u32]),
        tile: (u16, u16),
        target: Option<u32>,
    ) -> CastAnswer {
        let found = self.rules.techs.binary_search_by_key(&tech_id, |t| t.id).ok();
        let Some(tech) = found.map(|at| self.rules.techs[at]) else { return CastAnswer::Refused };
        let class = u8::try_from(tech.calamity).ok().and_then(|p| self.calamity_class(p));
        let Some(class) = class.filter(|c| c.kind != 0).copied() else {
            return CastAnswer::Refused;
        };
        if self.unit(caster).is_none() {
            return CastAnswer::Refused;
        }
        let victim = target.filter(|_| class.on_unit()).and_then(|id| self.unit(id)).copied();
        let at = victim.map_or((u32::from(tile.0), u32::from(tile.1)), |v| self.anchor(&v));
        let mut answer = CastAnswer::Refused;
        let casters = selected.iter().filter_map(|id| self.unit(*id));
        for by in casters.filter(|u| u.owner == player && tech.produced_by(u.class)) {
            answer = self.cast_answer_of(by, &class, at, victim.as_ref());
            if answer == CastAnswer::Allowed {
                break;
            }
        }
        assert!(answer != CastAnswer::Immune || class.respects_immunity, "only such a class");
        assert!(answer != CastAnswer::Allowed || !class.on_unit() || victim.is_some());
        answer
    }

    /// One caster's `CanCast` (004a8952) and then its class's slot 19: a living caster with the
    /// power's cost, a tile of the map its player has explored, no immunity area there for a
    /// class that respects them, and the place's or the unit's own test.
    fn cast_answer_of(
        &self,
        by: &crate::units::Unit,
        class: &crate::calamity::Class,
        at: (u32, u32),
        victim: Option<&crate::units::Unit>,
    ) -> CastAnswer {
        let side = self.map.side();
        let on_map = at.0 < side && at.1 < side;
        if !by.alive || by.hit_points < 1 || by.mana < class.cost || !on_map {
            return CastAnswer::Refused;
        }
        let tile = (u16::try_from(at.0).expect("on the map"), u16::try_from(at.1).expect("on"));
        if !self.explored(by.owner, at) {
            return CastAnswer::Refused;
        }
        if !self.cast_allowed(by.owner, class, tile) {
            return CastAnswer::Immune;
        }
        let fits = match victim {
            Some(victim) => self.unit_power_fits(class, by.id, victim),
            None => !class.on_unit() && self.calamity_place_fits(by.owner, class, tile),
        };
        assert!(by.mana >= class.cost, "a caster with the power");
        assert!(!fits || class.on_unit() == victim.is_some(), "a unit for a power on units");
        if fits { CastAnswer::Allowed } else { CastAnswer::Refused }
    }

    /// Whether ammunition type `ammunition` can hurt `target` at all, as the airport's command
    /// mode asks of an enemy under the cursor (`HandleSetAirportCommandMouse_006587bc`): its
    /// class may be targeted (slot 26) and the family table's entry is above 0.
    pub fn ammunition_hurts(&self, ammunition: i32, target: u32) -> bool {
        let Some(on) = self.unit(target) else { return false };
        let targetable = !self.rules.catalog.in_set(crate::conversion::FLARE_SET, on.class);
        let family = self.rules.combat.family_fraction(
            self.class_of(on).family,
            ammunition,
            crate::combat::Handicap::None,
        );
        assert!(family.is_finite(), "the table's number");
        assert!(on.id == target, "the unit asked for");
        targetable && family > 0.0
    }

    /// Whether `attacker` may attack `target` at all (`CanAttackTarget_004c02a3`, with the
    /// attacker in ECX and the target's class): the attacker's stats have an attack
    /// (`stats+0xd8` above 0), the target's class may be targeted (class slot 26, false only
    /// for the scenario flares, unit set 138) and the family table's entry for the target's
    /// family (`class+0x4c4`) and the attacker's ammunition (`class+0x4c8`) is above 0. False
    /// when either is gone.
    pub fn may_attack(&self, attacker: u32, target: u32) -> bool {
        let (Some(by), Some(on)) = (self.unit(attacker), self.unit(target)) else { return false };
        let armed = self.kind(by.owner, by.class).attack > 0.0;
        let targetable = !self.rules.catalog.in_set(crate::conversion::FLARE_SET, on.class);
        let family = self.rules.combat.family_fraction(
            self.class_of(on).family,
            self.class_of(by).ammo_type,
            crate::combat::Handicap::None,
        );
        let may = armed && targetable && family > 0.0;
        assert!(!may || armed, "only an armed unit attacks");
        assert!(!may || family > 0.0, "the family table lets it");
        may
    }

    /// Whether `gatherer` may gather `target` (`CanGatherTarget_00616255`, as the hover
    /// pointer asks it of the selection's first gatherer): see the search's test. False when
    /// either is gone.
    pub fn may_gather(&self, gatherer: u32, target: u32) -> bool {
        let (Some(by), Some(on)) = (self.unit(gatherer), self.unit(target)) else { return false };
        let may = self.gatherable(by, on);
        assert!(!may || on.amount > 0, "something left to gather");
        assert!(!may || gatherer != target, "never itself");
        may
    }

    /// Whether priest `priest` may convert `target` (the priest class's slot 55, `+0xdc`,
    /// `EEUCBasicPriest::virtual_55` 00600381, as the hover pointer asks it). False when either
    /// is gone or `priest` is no priest.
    pub fn may_convert(&self, priest: u32, target: u32) -> bool {
        let (Some(by), Some(on)) = (self.unit(priest), self.unit(target)) else { return false };
        let is_priest = crate::conversion::PRIEST_KINDS.contains(&self.class_of(by).unit_class);
        let may = is_priest && self.convertible(by, on);
        assert!(!may || is_priest, "only priests convert");
        assert!(!may || priest != target, "never itself");
        may
    }

    /// Whether a conversion immunity alone keeps priest `priest` from converting `target` (the
    /// out byte of slot 55, 00600381, which the hover pointer turns into the protected
    /// conversion pointer). False when either is gone or `priest` is no priest.
    pub fn conversion_protected(&self, priest: u32, target: u32) -> bool {
        let (Some(by), Some(on)) = (self.unit(priest), self.unit(target)) else { return false };
        let is_priest = crate::conversion::PRIEST_KINDS.contains(&self.class_of(by).unit_class);
        let protected = is_priest && self.conversion_protected_by(by, on);
        assert!(!protected || is_priest, "only priests convert");
        assert!(!protected || !self.may_convert(priest, target), "protected, not converted");
        protected
    }

    /// Where the segment from `start` to `end` meets `unit`'s physical model, as a share of the
    /// way (`GEPhysicalModel::Intersects` at detail 2, its triangles, within the segment), as the
    /// picker casts the cursor's ray (`FUN_0050ec37`). `None` when it misses, or without the
    /// unit or the models.
    pub fn line_hit(&self, unit: u32, line: ([f32; 3], [f32; 3])) -> Option<f32> {
        self.line_hit_at(unit, line, 2, 1.0)
    }

    /// As [`World::line_hit`] at `detail` (1 the models' boxes, 2 their triangles), the model
    /// scaled by `factor`, as the picker scales a draw entry's scale (`+0x44`) for its passes
    /// (`FUN_0050ec37`).
    pub fn line_hit_at(
        &self,
        unit: u32,
        (start, end): ([f32; 3], [f32; 3]),
        detail: u32,
        factor: f32,
    ) -> Option<f32> {
        assert!(factor.is_finite() && factor > 0.0, "a scale");
        assert!((1..=2).contains(&detail), "the box or the triangles");
        let found = self.unit(unit)?;
        let mut body = self.body_of(found)?;
        body.scale *= factor;
        let line = crate::physical::Line::toward(start, end);
        let mut t = 0.0;
        let hit = crate::physical::line_hits(&body, &line, detail, true, &mut t);
        assert!(!hit || !t.is_nan(), "a share of the way");
        assert!(found.id == unit, "the unit asked for");
        hit.then_some(t)
    }

    /// `unit`'s root model's sphere as it stands: its centre and radius
    /// (`crate::physical::root_sphere`); `None` without the unit or the models.
    pub fn model_sphere(&self, unit: u32) -> Option<([f32; 3], f32)> {
        let found = self.unit(unit)?;
        let body = self.body_of(found)?;
        let sphere = crate::physical::root_sphere(&body);
        assert!(sphere.1 >= 0.0 || sphere.1.is_nan() || body.scale < 0.0, "a radius");
        assert!(found.id == unit, "the unit asked for");
        Some(sphere)
    }

    /// How many levels of detail `unit`'s root model has; `None` without the unit or the models.
    pub fn model_lods(&self, unit: u32) -> Option<u32> {
        let body = self.body_of(self.unit(unit)?)?;
        let lods = body.model.lods();
        assert!(lods >= 1, "a model has a level");
        Some(lods)
    }

    /// Whether `inside` holds for any corner of any triangle of `unit`'s models at level of
    /// detail `lod`, placed as it stands (`FUN_0050e9e9`, the selection box's test); `None`
    /// without the unit or the models.
    pub fn any_model_corner(
        &self,
        unit: u32,
        lod: u32,
        inside: impl FnMut([f32; 3]) -> bool,
    ) -> Option<bool> {
        let found = self.unit(unit)?;
        let body = self.body_of(found)?;
        let any = crate::physical::any_corner(&body, lod, inside);
        assert!(found.id == unit, "the unit asked for");
        Some(any)
    }

    /// Whether objects of `class` are wall pieces (unit set 9, `class+0x612`).
    pub fn is_wall_piece(&self, class: u16) -> bool {
        let wall = self.rules.catalog.in_set(crate::chains::WALL_SET, class);
        assert!(!wall || self.class(class).is_some(), "a wall piece of the rules");
        wall
    }

    /// The outermost unit of `unit`'s chain (`+0x1cc`, a gate's head), as the picker returns it;
    /// `unit` itself without a chain or when gone.
    pub fn outermost(&self, unit: u32) -> u32 {
        let Some(index) = self.index_of(unit) else { return unit };
        let head = self.units()[crate::map::index(self.chain_head(index))].id;
        assert!(self.unit(head).is_some(), "a unit of the world");
        assert!(head == unit || self.unit(unit).is_some(), "the chain of a unit");
        head
    }

    /// Whether `unit`'s class heals (the class flag `+0x624` the hover pointer tests on the
    /// selection's leader): in the healers' unit set, with healing points. False when gone.
    pub fn is_healer(&self, unit: u32) -> bool {
        let Some(found) = self.unit(unit) else { return false };
        let heals = self.heals(found);
        assert!(found.id == unit, "the unit asked for");
        heals
    }

    /// Whether `healer` would heal `target` (`CanHealUnit_00630e07`): a class with a healable
    /// set, a target other than itself that needs healing, of a class in that set. False when
    /// either is gone.
    pub fn may_heal_now(&self, healer: u32, target: u32) -> bool {
        let (Some(by), Some(on)) = (self.unit(healer), self.unit(target)) else { return false };
        let may = self.healable(by, on);
        assert!(!may || healer != target, "a healer never heals itself");
        assert!(!may || self.may_heal(healer, target), "of a class in the heal set");
        may
    }
}
