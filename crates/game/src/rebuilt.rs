//! A unit the original rebuilds as a new one (`notes/units.md` 5.3).
//!
//! An upgrade by tech (`TechEffectConvertUnits` 005ba59d), a full garrison's upgrade
//! (`FUN_006147b0`), a gate's parts rebuilt with their head (`EEUCGate::virtual_8` 00601fc5),
//! all through `ReplaceUnitWithClass_0062f192`, and an owner change (`ChangeUnitOwner_00638670`)
//! make a new unit through the class factory (`ReplaceUnitForNewOwner_0062f2e5` →
//! `CreateUnitAtTile` 0061ed60), copy the old one into it and kill the old one silently
//! (`Kill(0, 1, 0)`, straight to Dead 6003, which queues it for delete). The new unit waits on its
//! owner's pending vector like any made in a tick: at the tick's end (`AddPendingUnits`
//! 0055f8bb → `AddUnit` 005549d1) it takes its owner's next serial as its id, joins its owner's
//! list in that id's bucket and asks to join the active list, so it goes to the back at the next
//! flush; the old one leaves its list at the tick's deletions and the active list at that flush.
//! Until then the walk of the active list finds only the old, dead one, so the unit takes no
//! turn for the rest of the tick.
//!
//! The port keeps one unit in its slot, with its state, as the copy does, and plays the new
//! one's part on it ([`World::rebuild_as_new`]): it takes the new id at once (nothing reads it
//! before the tick's end but lookups, which no longer find the old id, as the original's find a
//! dead unit), leaves every selection, as the dead one does, waits for the tick's end to move
//! on the active list ([`Unit::rebuilt`] keeps its turns off until then), and moves to its new
//! bucket. The old one's place on its owner's list is held until the tick's deletions
//! ([`World::list_replaced`]), so the first new unit of its bucket takes that place. On the
//! world's list it leaves its place and is placed at the tick's end with no hint, as the new
//! unit is (`crate::unit_list`).
//!
//! The old unit's kill reaches its owner's `OnUnitKilled` (0055c397), and a finished new one
//! was gained before it (`OnUnitGained` 00555ce7): the towns see the new unit join and then the
//! old one leave, which takes the shared tile out ([`World::rebuilt_old_leaves_towns`]); at the
//! tick's end the new unit's `AddUnit` (slot 48, `OnBuildingCompleted` 0055c315) adds it to its
//! towns again ([`World::rebuilt_added`]). What the old unit leaves with its kill and the new one
//! starts afresh is `crate::transfer`'s.
//!
//! The old, dead unit still takes its turn when the walk comes to it later in the tick
//! (`TickUnit_00547e0e` runs the class's update, slot 45, whatever the unit's action), and that
//! update steps its animation (slot 47, 0062462b): entering Dead changed no animation, so a held
//! idle whose loop delay runs out picks the next one, with its draw ([`World::old_unit_turn`];
//! NeoEE, fair game 98010, tick 11620). The rest of that update does nothing another unit can
//! tell (`notes/units.md` 5.2).

use crate::units::Unit;
use crate::world::World;

/// `count` builders as [`Unit::builders_kept`] holds them.
pub(crate) fn kept_count(count: u32) -> i16 {
    let kept = i16::try_from(count).unwrap_or(i16::MAX);
    assert!(kept >= 0, "a count");
    assert!(u32::from(kept.unsigned_abs()) <= count, "no builder made up");
    kept
}

impl World<'_> {
    /// The count of builders that `EEComplexUnit::CopyFrom` (005ea047) gives the unit made of
    /// unit `index`: its own `+0x274`, which only the first part of a chain holds. The builders'
    /// goals name the old unit until the tick's end, so all of it is the new one's remainder
    /// ([`Unit::builders_kept`]) until [`World::settle_builders`] takes off those that follow.
    pub(crate) fn builders_carried(&self, index: u32) -> i16 {
        assert!(index < self.unit_count, "a unit of the table");
        let first = self.chain_head(index) == index;
        let id = self.units[crate::map::index(index)].id;
        let counted = if first { self.builders_counted(id) } else { 0 };
        let kept = kept_count(counted);
        assert!(first || kept == 0, "a part holds none");
        kept
    }

    /// Unit `index`, already `owner`'s, is rebuilt as a new unit of `class` (see the module's
    /// note): the class factory's bob phase and the owner's next serial are spent, the unit
    /// takes that serial's id, leaves every selection, moves to its new bucket of its owner's
    /// list and, at the tick's end, to the back of the active list. Returns whether the factory
    /// drew.
    pub(crate) fn rebuild_as_new(&mut self, index: u32, owner: u8, class: u16) -> bool {
        assert!(index < self.unit_count, "a unit of the table");
        assert_eq!(self.units[crate::map::index(index)].owner, owner, "the new owner's already");
        // `Initialize_005ed24b` gives the new unit its class's body scale (`+0x174`) and
        // collision radius (`+0x244`), and `CopyFrom` (005e979b) copies neither. The scale
        // decides where the unit is shot at (`GetAimPoint_00633413`).
        let made = &self.rules.classes[usize::from(class)];
        let (scale, radius) = (made.model_scale, made.inner_collision_sphere);
        let unit = &mut self.units[crate::map::index(index)];
        (unit.scale, unit.collision_radius) = (scale, radius);
        let serial = self.serials[usize::from(owner)];
        let drawn = self.rebuilt_in_place(owner, class);
        // A carrier is gained as it is made, which moves the old one off its tile before the
        // new one copies its place.
        if self.added.ticking {
            self.carrier_rebuilt(index);
        }
        // The new unit takes its class's media reference as any unit made
        // (`EEUnit::RequestClassMedia_00616bf5`); the old one gives its own up at the tick's
        // deletions (`World::release_unheld`).
        self.reference_class(owner, class);
        // Outside a tick (a file's load and the start's set-up, which apply the players' techs
        // to the units the file made) the unit keeps the id and place the file gave it
        // **[port: the original restores those units as they were saved; only the serial and
        // the draw are spent, as before]**.
        if !self.added.ticking {
            self.units[crate::map::index(index)].selected = 0;
            // A unit given to another owner left its list (`World::set_owner`): it joins the
            // new owner's in the bucket of the serial spent.
            if self.units[crate::map::index(index)].list_bucket == crate::owner_lists::UNLISTED {
                self.list_add(index, serial);
            }
            return drawn;
        }
        self.rebuilt_levels_ground(index, class);
        let id = u32::from(owner) << 24 | serial;
        self.list_replaced(index);
        let old = self.units[crate::map::index(index)].id;
        self.units[crate::map::index(index)].builders_kept = self.builders_carried(index);
        // The images are of the old unit: a player that remembers it has none of the new one.
        self.units[crate::map::index(index)].fog = crate::fog_images::Fog::default();
        self.reid(index, id);
        self.load_goals_name(index, old);
        self.given_up.follow(index, (old, id));
        self.repoint_chains(old, id);
        self.launcher_rebuilt(index, old);
        self.queue_tails.follow(old, id);
        // Made through the class's `CreateUnitAtTile`, it enters Idle, whose slot 50 lists a
        // computer player's citizen (`OnUnitCreated_0048b344`), its build queue still empty.
        if drawn {
            self.gatherers_listed(index, true);
        }
        // `RTSPlayer::AddPendingUnits` adds the new unit once, and once is its class's tech
        // researched (`EEPlayer::AddUnit` 005549d1): it's queued here and nowhere else.
        self.list_made(index);
        self.rebuilt_relists(index);
        self.units[crate::map::index(index)].selected = 0;
        if self.defer_rebuilt(index) {
            let unit = &mut self.units[crate::map::index(index)];
            unit.rebuilt = true;
            // Its sight waits for its `AddUnit`; until then its old owner sees what the old
            // unit's body does (`crate::sight`).
            if unit.sight_waits == 0 {
                unit.sight_waits = u8::try_from(old >> 24).expect("a player slot") + 1;
            }
        } else {
            self.rebuilt_joins(index);
        }
        assert!(self.added.ticking, "a rebuild in play");
        let unit: &Unit = &self.units[crate::map::index(index)];
        assert_eq!(unit.id, id, "the new unit's id");
        assert_eq!(unit.selected, 0, "in no selection");
        drawn
    }

    /// The shots in flight that the unit of the id `old`, now rebuilt in slot `index`, launched
    /// go on naming it, and remember the tile it stood on ([`crate::shots::Source::rebuilt_at`])
    /// and its high mode ([`World::launcher_leaves`]).
    fn launcher_rebuilt(&mut self, index: u32, old: u32) {
        let unit = self.units[crate::map::index(index)];
        assert!(unit.id != old, "a new id");
        self.launcher_leaves(old, unit.high);
        if unit.held {
            return;
        }
        let tile = crate::physics::waypoint(self.anchor(&unit));
        for shot in &mut self.shots[..self.shot_count] {
            if shot.source.id == old {
                shot.source.rebuilt_at = Some(tile);
            }
        }
        assert!(u32::from(tile.0) < self.map.side(), "on the map");
    }

    /// The class factory levels the ground under the building it makes (`CreateUnitAtTile`
    /// 00600d6c -> `CreateUnit` 0061eb9d -> `FlattenGroundUnderBuilding_0061d80b`), one made in
    /// another's place too: from the old one's low tile (`ReplaceUnitForNewOwner_0062f2e5`
    /// passes `+0x1c`, `+0x20`), at the new `class`'s size. A neighbour built since may have
    /// lowered a vertex they share, and the whole footprint then goes down to it. The new
    /// building stands at the old one's height all the same, which `CopyFrom` copies
    /// ([`World::rebuilt_afresh`]).
    fn rebuilt_levels_ground(&mut self, index: u32, class: u16) {
        let unit = self.units[crate::map::index(index)];
        assert!(self.added.ticking, "a rebuild in play");
        let size = |class: u16| self.rules.classes[usize::from(class)].tile_size.clamp(1, 16);
        let (x, y) = unit.corner(size(unit.class));
        #[allow(clippy::cast_precision_loss, reason = "a tile under 512 and half a footprint")]
        let middle = |low: u32| low as f32 + size(class) as f32 * 0.5;
        let center = (middle(x), middle(y));
        assert_eq!(crate::units::footprint_corner(center, size(class)), (x, y), "its low tile");
        self.hold_tilts(class, center);
        self.flatten_under(class, center);
    }

    /// Unit `index`, rebuilt in a tick, leaves its place on the world's list and waits for the
    /// tick's end to be placed as a new unit (`crate::unit_list`): `ReplaceUnitForNewOwner_0062f2e5`
    /// makes it through `CreateUnitAtTile` with no hint (it pushes 0, read from the binary at
    /// 0062f308), so it goes before every unit of its key, the old one among them, which leaves
    /// at the tick's deletions. A unit still waiting for its first placement waits on. Returns
    /// whether it moved.
    fn rebuilt_relists(&mut self, index: u32) -> bool {
        assert!(self.added.ticking, "a rebuild in play");
        if !self.unit_list.is_linked(index) {
            return false;
        }
        self.unit_list.remove(index);
        self.unit_list_made(index);
        assert!(!self.unit_list.is_linked(index), "placed at the tick's end");
        true
    }

    /// The chains that named the old unit name the new one: a gate's parts and an Airport's
    /// pieces, which the original links again to the new units it makes
    /// (`EEUCGate::virtual_8` 00601fc5, `crate::runway_pieces`), and a unit's container, which
    /// `ReplaceUnitWithClass_0062f192` tells of the new unit (its slot 0x20). Run once a
    /// rebuild, never per tick.
    pub(crate) fn repoint_chains(&mut self, old: u32, id: u32) {
        assert_ne!(old, id, "a new id");
        assert_ne!(id, 0, "an id, not the chain's end");
        let (old, id) = (crate::chains::link_to(old), crate::chains::link_to(id));
        let count = crate::map::index(self.unit_count);
        for unit in &mut self.units[..count] {
            if unit.container == old {
                unit.container = id;
            }
            if unit.next == old {
                unit.next = id;
            }
        }
    }

    /// The new unit's gain (`ReplaceUnitForNewOwner_0062f2e5`'s `SetConstructionFinished(1, 0,
    /// 1)` for a finished building, reaching `EEPlayer::OnUnitGained` 00555ce7) for unit
    /// `index` alone, without its chain: the units on its footprint are moved
    /// (`ClearUnitsFromBuildingFootprint_0055b4ad`) and it joins its owner's towns
    /// (`AddBuildingToTowns_00554f11`). Then the sectors under it are queued
    /// (`World::gain_queues_sectors`). The old unit still holds its tile there, and a town's
    /// tiles are a set, so the tile is not added twice. Returns the units moved.
    pub(crate) fn rebuilt_gained_alone(&mut self, index: u32) -> u32 {
        let unit = self.units[crate::map::index(index)];
        assert!(unit.alive, "the new unit stands");
        if unit.foundation || !crate::units::is_building(self.class_of(&unit)) {
            return 0;
        }
        let moved = self.evict_from_footprint(index);
        self.town_gained(index);
        self.gain_queues_sectors(index);
        self.keeper_gained(index);
        self.centers_gained_in_play(index);
        assert_eq!(self.units[crate::map::index(index)].id, unit.id, "the unit stays itself");
        moved
    }

    /// The old unit's kill at the end of its rebuild as another class (`Kill(0, 1, 0)` from
    /// `ReplaceUnitWithClass_0062f192`; an owner change's is `World::town_lost_to`), as far as
    /// its owner's towns go: having hit points, it reaches its owner's `OnUnitKilled` (0055c397,
    /// player slot 49, from `EEComplexUnit::Kill` 005ed43f), which takes it out of every town
    /// holding its tile (`RemoveBuildingFromTowns_00559eca`), finished or not. That runs after
    /// the new unit joined them, and a town's tiles are a set: so the town loses the tile the
    /// new unit stands on, resyncing its points (with their draws) when it was a hull vertex,
    /// and leaving the list when it was the last. `old` is the unit as it was before the
    /// rebuild; the port's one unit plays it for the loss. Only in play, as the new id
    /// ([`World::rebuild_as_new`]) **[port: a file's set-up keeps its units as they were]**.
    /// Returns how many towns `old`'s owner lost.
    pub(crate) fn rebuilt_old_leaves_towns(&mut self, index: u32, old: Unit) -> u32 {
        if !self.added.ticking || !old.alive || old.held {
            return 0;
        }
        let at = crate::map::index(index);
        let new = self.units[at];
        assert_eq!((new.x, new.y), (old.x, old.y), "the new unit stands where the old one did");
        let before = self.town_list(old.owner).towns().len();
        self.units[at] = old;
        self.town_lost(index);
        // The same call then queues the sectors under it for the next tick (`FUN_004288a7` with
        // 1): a finished unit's gain asked first, so this sets the time for a begun site alone.
        self.queue_sub_sectors(index, true);
        assert!(self.units[at] == old, "the loss changes the towns, not the unit");
        self.units[at] = new;
        let after = self.town_list(old.owner).towns().len();
        assert!(after <= before, "towns only go");
        u32::try_from(before - after).expect("bounded by TOWNS_MAX")
    }

    /// The old unit's kill opens its footprint at once: a building without hit points refuses
    /// nobody (005ec317's last test), and the unit made in its place, `index`, is on no tile's
    /// list until the tick's end (`World::place_queued_units`), so until then nothing standing
    /// there refuses a mover (`IsTilePassableForUnit_0062c7c8` asks the tile's objects). `old` is
    /// the unit as it was, which the tick's count holds when it was on its tiles. The next tick
    /// counts the new unit.
    pub(crate) fn rebuilt_old_unblocks(&mut self, index: u32, old: &Unit) {
        assert!(index < self.unit_count, "a unit of the table");
        // One that waits for no placement keeps its tiles, as in `World::rebuilt_afresh`.
        if old.listed == 0 || !self.unit_list.waiting().any(|waiting| waiting == index) {
            return;
        }
        assert!(self.units[crate::map::index(index)].id != old.id, "a new unit");
        let Some(blocker) = self.blocker_as(index, old).filter(|b| b.blocks) else { return };
        assert!((1..=16).contains(&blocker.size), "a footprint, as the count holds it");
        let corner = (u32::from(blocker.corner.0), u32::from(blocker.corner.1));
        self.map.remove_blocker(corner, u32::from(blocker.size), blocker.tree);
        self.rosters.blockers.known = false;
    }

    /// The same kill as far as a computer player's unit manager goes: `OnUnitKilled` (slot 49,
    /// 0043f736 -> 0046e246 -> `RequeueDeadUnit` 00490866) takes the old unit out of the record
    /// of its class. The new one is registered under its own class by its `AddUnit` (slot 48,
    /// 0043f702 -> `RegisterUnit` 004905df): at the tick's end ([`World::rebuilt_added`]), or
    /// here when it does not wait for one. `old` is the unit as it was before the rebuild. Its
    /// resource centers let the old one go too (`ForgetBuilding` 00488a74), and the groups and
    /// the personnel go on with the new one ([`World::followed_by_rebuilt`]).
    pub(crate) fn rebuilt_old_leaves_records(&mut self, index: u32, old: Unit) {
        assert!(index < self.unit_count, "a unit of the table");
        if !old.alive {
            return;
        }
        let at = crate::map::index(index);
        let new = self.units[at];
        assert_eq!(new.owner, old.owner, "an owner change has its own loss and gain");
        self.units[at] = old;
        self.computer_lost(index);
        self.units[at] = new;
        if new.id != old.id {
            self.centers_forget(old.owner, old.id);
            self.followed_by_rebuilt(&old, index);
        }
        if !new.rebuilt {
            self.computer_gained(index);
        }
    }

    /// The new unit has given nothing up: the targets the old one had (`+0xa0`) go with it. They
    /// go at the tick's end, not at the rebuild, because a computer player's groups still hold
    /// the old unit until the swap, and ask it what it can attack: `CanAttackTarget_00463b0d`
    /// reads the record's unit (`+0x44`), dead and on its tile, whose marks still hold. In
    /// NeoEE's game 5019 (tick 11,551) a group of one Priest upgraded that tick dropped the
    /// building it had given up from its scan's list; the port's kept it. Nothing else reads
    /// the marks before then: the new unit takes no turn.
    pub(crate) fn rebuilt_marks_go(&mut self, index: u32) {
        assert!(index < self.unit_count, "a unit of the table");
        self.units[crate::map::index(index)].unreachable =
            crate::behavior::unreachable::Set::default();
        self.given_up.clear(index);
        assert_eq!(self.units[crate::map::index(index)].unreachable.count, 0, "none given up");
    }

    /// The tick's end for unit `index`, rebuilt in it (`AddUnit` 005549d1 for the new unit,
    /// `DeleteQueuedUnits` 0055f947 for the old): it leaves its place on the active list and,
    /// standing, asks to join at the back, as a placed unit does.
    pub(crate) fn rebuilt_joins(&mut self, index: u32) {
        assert!(index < self.unit_count, "a unit of the table");
        self.sees_when_added(index);
        self.units[crate::map::index(index)].rebuilt = false;
        self.units[crate::map::index(index)].old_idle_due = false;
        // Its marks go with its swap, which comes later (`World::swaps_done`).
        if !self.units[crate::map::index(index)].swap_waits {
            self.rebuilt_marks_go(index);
        }
        let unit = self.units[crate::map::index(index)];
        // A unit killed in the tick that rebuilt it is added as any other: `AddUnit` (005549d1)
        // asks for it at the back, an inert one too, for its hit points are gone.
        if unit.deleted || unit.held {
            return;
        }
        self.take_off_active(index);
        if self.joins_when_placed(index) {
            self.request_join(index);
        }
        assert!(!self.units[crate::map::index(index)].rebuilt, "its turns back");
        assert!(!self.units[crate::map::index(index)].leaving, "it asks to leave nothing");
    }

    /// Notes whether `old`, the unit `index` was rebuilt from, draws for its next idle if its
    /// turn is still to come this tick: it holds an idle that loops, and this tick's step ends
    /// the loop delay (`AdvanceAnimation_0062462b`), in a class whose update steps animations.
    pub(crate) fn old_idle_noted(&mut self, index: u32, old: &Unit) {
        let playing = self.kind(old.owner, old.class).animations[usize::from(old.animation)];
        let waited = old.frame_milliseconds.wrapping_add(self.step_milliseconds());
        let ends = old.animation_held && playing.looping;
        let due = ends && waited >= playing.loop_delay_milliseconds && self.idling(old);
        let steps = old.alive && !crate::tick::only_produces(self.class_of(old));
        let unit = &mut self.units[crate::map::index(index)];
        // Rebuilt twice in a tick, the unit in the middle was never on the active list.
        unit.old_idle_due |= unit.rebuilt && due && steps;
        assert!(unit.rebuilt || !unit.old_idle_due, "only while the old one is there");
        assert!(unit.id != old.id, "noted once it is a new unit");
    }

    /// The turn of the dead unit that `index` was rebuilt from this tick (see the module's
    /// note): the step of its animation, with the draw for its next idle when that is due, which
    /// only a shot sees ([`World::old_pose_turn`]). Returns whether it drew.
    pub(crate) fn old_unit_turn(&mut self, index: u32) -> bool {
        let unit = &mut self.units[crate::map::index(index)];
        assert!(unit.rebuilt, "rebuilt this tick");
        let due = core::mem::take(&mut unit.old_idle_due);
        if !self.old_pose_turn(index) && due {
            self.idle_pick(index);
        }
        assert!(!self.units[crate::map::index(index)].old_idle_due, "one turn a tick");
        due
    }

    /// The rest of the new unit's `AddUnit` (005549d1) at the tick's end for unit `index`,
    /// rebuilt in it: its owner's slot 48 (`OnBuildingCompleted` 0055c315) runs for it as for
    /// any unit added, so a standing building joins its owner's towns again
    /// (`AddBuildingToTowns_00554f11`): the tile the old unit's kill took out of the set comes
    /// back, and a lone building's town is founded anew. A computer player's unit manager
    /// registers it (0043f702 -> `RegisterUnit` 004905df), once for a unit rebuilt twice in the
    /// tick, whose first self is dead by now. A herd animal waits to join a herd
    /// (`FUN_00554bfd`) and a blocking unit's sectors are queued with the upkeep's delay
    /// (`FUN_004288a7(unit, 0)`). Returns the town points made.
    pub(crate) fn rebuilt_added(&mut self, index: u32) -> u32 {
        assert!(index < self.unit_count, "a unit of the table");
        let unit = self.units[crate::map::index(index)];
        assert!(!unit.rebuilt, "its joining done first");
        // The new unit's `AddUnit` counts it toward keeping its player in, dead or not
        // (`crate::keep_alive`).
        self.keeper_added(index);
        if unit.alive && !self.registered(unit.id) {
            self.computer_gained(index);
            self.rally_to_held(unit.owner, unit.id);
        }
        if !unit.alive || unit.held {
            return 0;
        }
        // Neither for a foundation still to begin (unit slot 22, asked of the unit added).
        let waiting = crate::sight::waiting_to_begin(&unit);
        let made = if waiting { 0 } else { self.town_gained(index) };
        self.join_added_animal(index);
        if !waiting {
            self.queue_sub_sectors(index, false);
        }
        assert_eq!(self.units[crate::map::index(index)].id, unit.id, "the unit stays itself");
        made
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use crate::world::tests::Fixture;
    use std::vec::Vec;

    /// A unit rebuilt while a tick runs takes its owner's next serial as its id at once, the
    /// old id finding nothing; it takes no turn until the tick's end, then goes to the back of
    /// the active list at the next flush, behind the unit made before it, and to its new
    /// bucket of its owner's list.
    #[test]
    fn a_rebuilt_unit_is_new_at_the_back() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(1);
        let first = world.spawn(1, 1, 3.5, 3.5, None).unwrap();
        world.spawn(1, 1, 5.5, 3.5, None).unwrap();
        world.spawn(1, 1, 7.5, 3.5, None).unwrap();
        world.step();
        assert_eq!(world.active_units().collect::<Vec<_>>(), [2, 1, 0], "back to front");
        world.added.ticking = true;
        world.rebuild_as_new(0, 1, 1);
        assert!(world.index_of(first).is_none(), "the old id gone");
        let id = world.units()[0].id;
        assert_eq!(id, 1 << 24 | 3, "the owner's next serial");
        assert!(world.units()[0].rebuilt, "no turn this tick");
        assert_eq!(world.active_units().collect::<Vec<_>>(), [2, 1, 0], "in place until the end");
        world.add_pending_units();
        world.added.ticking = false;
        assert!(!world.units()[0].rebuilt, "turns again");
        world.step();
        assert_eq!(world.active_units().collect::<Vec<_>>(), [0, 2, 1], "at the back");
        let listed = world.owner_list(1).map(|s| world.units()[s as usize].id & 0xff);
        assert_eq!(listed.collect::<Vec<_>>(), [1, 2, 3], "in its new bucket, at the tail");
        assert!(world.list_holds());
        assert!(world.owner_lists_hold());
    }

    /// A unit rebuilt in a tick answers for the old one's marks until the tick's end, those in
    /// the pool with its own, and has none after (NeoEE's game 5019, tick 11,551).
    #[test]
    fn the_old_units_marks_hold_until_the_ticks_end() {
        let mut fixture = Fixture::sized(32);
        fixture.players = 3;
        let mut world = fixture.world(3);
        world.spawn(1, 1, 28.5, 32.5, None).unwrap();
        let foes: u8 = 10;
        for at in 0..foes {
            world.spawn(2, 1, 30.5 + f32::from(at % 5), 30.5 + f32::from(at / 5), None).unwrap();
            world.mark_unreachable(0, u32::from(at) + 1);
        }
        world.added.ticking = true;
        let old = world.units()[0];
        world.rebuild_as_new(0, 1, 1);
        world.rebuilt_afresh(0, &old);
        assert!(world.units()[0].id != old.id && world.units()[0].rebuilt, "a new unit");
        for foe in 1..=u32::from(foes) {
            assert!(world.marked_unreachable(0, foe, true), "{foe} given up by the old one");
        }
        world.add_pending_units();
        world.added.ticking = false;
        for foe in 1..=u32::from(foes) {
            assert!(!world.marked_unreachable(0, foe, false), "{foe} not by the new one");
        }
        assert_eq!(world.older_marks(0).count(), 0, "nor in the pool");
    }

    /// Two units rebuilt in one tick, the second taking an id of the first's old bucket: the new
    /// ones join (0055f8bb) before the old ones go (0055f947), so the second joins behind the
    /// first's old self and takes its place, not the tail. In NeoEE's game 319 a tech at tick
    /// 9,309 put unit 23a where 3a had been, and the port's at the tail, so that a computer
    /// player's citizen went to another Farm plot at 11,396 (branch 8).
    #[test]
    fn a_rebuilt_units_bucket_is_held_until_the_deletions() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(1);
        for x in [3.5, 5.5, 7.5] {
            world.spawn(1, 1, x, 3.5, None).unwrap();
        }
        world.step();
        world.added.ticking = true;
        world.rebuild_as_new(1, 1, 1);
        world.serials[1] = 129;
        world.rebuild_as_new(2, 1, 1);
        assert_eq!(world.owner_list(1).collect::<Vec<_>>(), [0], "the old ones answer no walk");
        assert_eq!(world.owner_list_ids(1).count(), 3, "but hold their places");
        assert_eq!(world.player_unit_count(1), 3, "each counted once");
        world.add_pending_units();
        world.delete_queued();
        world.added.ticking = false;
        let serials = world.owner_list_ids(1).map(|id| id & 0xff_ffff);
        assert_eq!(serials.collect::<Vec<_>>(), [0, 129, 3], "129 where 1 was, 3 at the tail");
        assert!(world.owner_lists_hold());
    }

    /// A building upgraded in play levels its ground again, as any the class factory makes: a
    /// neighbour built since took the vertices they share down, so the whole footprint follows
    /// to that level, and the building keeps its height. The two levels are NeoEE's own round a
    /// Settlement at (81, 76) that became a Town Center (deathmatch 1125, tick 8,111): 3ed10467
    /// as it was built, 3ed10423 after the upgrade. A citizen walking there at 8,145 climbed
    /// from the lower ground, and slowed. Outside a tick nothing is levelled.
    #[test]
    fn an_upgraded_building_levels_its_ground_again() {
        let (built, lowered) = (f32::from_bits(0x3ed1_0467), f32::from_bits(0x3ed1_0423));
        for ticking in [true, false] {
            let mut fixture = Fixture::new();
            fixture.classes[4].tile_size = 2;
            fixture.classes.resize(6, fixture.classes[4]);
            assert!(crate::units::levels_ground(5, fixture.classes[5].unit_class, 2));
            let mut world = fixture.world(1);
            world.map_mut().set_heights((0, 0), (12, 12), built);
            let id = world.spawn(1, 4, 6.0, 6.0, None).unwrap();
            let index = world.index_of(id).unwrap();
            let height = world.units()[crate::map::index(index)].z;
            world.map_mut().set_heights((4, 7), (6, 8), lowered);
            world.added.ticking = ticking;
            world.upgrade_garrison(index, 5);
            let vertex = |x: u32, y: u32| world.map().vertex_height(x, y).unwrap().to_bits();
            let under = if ticking { lowered } else { built }.to_bits();
            for (x, y) in [(5, 5), (6, 5), (7, 5), (5, 6), (6, 6), (7, 6), (7, 7)] {
                assert_eq!(vertex(x, y), under, "({x}, {y}), ticking {ticking}");
            }
            assert_eq!(vertex(6, 7), lowered.to_bits(), "the neighbour's");
            assert_eq!(vertex(8, 6), built.to_bits(), "past the footprint");
            let unit = world.units()[crate::map::index(index)];
            assert_eq!((unit.class, unit.z.to_bits()), (5, height.to_bits()), "as high as before");
            world.added.ticking = false;
        }
    }

    /// A unit upgraded to a class of another model scale takes that scale and that class's
    /// collision radius, so what aims at it aims at the new body's height: NeoEE has 0.4 for a
    /// Maceman (class 21) that was a Clubman of 0.44 (work game 87009, tick 8838), and 0.96 for a
    /// Pikeman that was a Spearman of 0.42 (88001, tick 11585).
    #[test]
    fn an_upgraded_unit_takes_its_new_classs_scale() {
        let mut fixture = Fixture::new();
        (fixture.classes[1].model_scale, fixture.classes[2].model_scale) = (0.44, 0.4);
        fixture.classes[2].inner_collision_sphere = 0.7;
        let mut world = fixture.world(1);
        world.spawn(1, 1, 3.5, 3.5, None).unwrap();
        world.step();
        assert_eq!(world.units()[0].scale, 0.44, "as made");
        world.added.ticking = true;
        world.convert_units(1, 1, 2);
        let unit = world.units()[0];
        assert_eq!((unit.class, unit.scale, unit.collision_radius), (2, 0.4, 0.7), "the new body");
    }

    /// A building made anew as another class stands at the height the old one had, whether a tech
    /// converted it or its garrison filled: NeoEE's Town Centers that had been Settlements
    /// stood a hundredth above the ground (0.418769 on 0.408769, computer game 50004), and the
    /// port's on it, so a shot at one met it on another tick.
    #[test]
    fn an_upgraded_building_keeps_its_height() {
        for filled in [true, false] {
            let mut fixture = Fixture::new();
            (fixture.classes[1].unit_class, fixture.classes[2].unit_class) = (2, 2);
            let mut world = fixture.world(1);
            world.map_mut().set_heights((0, 0), (12, 12), 0.408_769);
            world.spawn(1, 1, 3.5, 3.5, None).unwrap();
            world.step();
            world.unit_mut(0).z = 0.418_769;
            world.added.ticking = true;
            if filled {
                world.upgrade_garrison(0, 2);
            } else {
                world.convert_units(1, 1, 2);
            }
            let unit = world.units()[0];
            assert_eq!((unit.class, unit.z), (2, 0.418_769), "garrison filled: {filled}");
        }
    }

    /// A building made anew in a tick lets movers onto its ground until the tick's end, whether its
    /// garrison filled, a tech converted it or it changed owner, and refuses them again from the
    /// next: the old one is dead and the new one not yet on its tiles. In NeoEE's LAN game 420
    /// (branch 3, tick 32,640) a giraffe stepped onto a Settlement's ground in the tick it became
    /// a Town Center, where the port turned it aside.
    #[test]
    fn a_building_made_anew_opens_its_ground_until_the_ticks_end() {
        for way in 0..3 {
            let mut fixture = Fixture::new();
            fixture.players = 3;
            for class in [1, 2] {
                (fixture.classes[class].unit_class, fixture.classes[class].blocks) = (2, true);
            }
            let mut world = fixture.world(1);
            let hall = world.spawn(1, 1, 5.5, 5.5, None).unwrap();
            let index = world.index_of(hall).unwrap();
            world.step();
            world.count_blockers();
            assert!(world.map().blocked(5, 5, false), "it stands");
            world.added.ticking = true;
            match way {
                0 => world.upgrade_garrison(index, 2),
                1 => assert_eq!(world.convert_units(1, 1, 2), None, "at the tick's end"),
                _ => world.set_owner(index, 2),
            }
            assert!(!world.map().blocked(5, 5, false), "way {way}: open once it is made anew");
            // Made anew once more, it has nothing left to open: another's block there stands.
            world.map_mut().add_blocker((5, 5), 1, false);
            let class = world.units()[index as usize].class;
            world.upgrade_garrison(index, if class == 1 { 2 } else { 1 });
            assert!(world.map().blocked(5, 5, false), "way {way}: taken off once");
            world.add_pending_units();
            world.delete_queued();
            world.added.ticking = false;
            world.refresh_blockers();
            assert!(world.map().blocked(5, 5, false), "way {way}: closed as the next tick counts");
        }
    }

    /// A unit upgraded while it holds an idle whose loop delay ends in this tick's step: the old
    /// one, dead, still draws once for its next idle at its turn (0062462b in 00605347), and
    /// what it picks shows on nothing. One with time left, or upgraded after its turn, draws
    /// nothing, and nothing is left of it when the tick ends (NeoEE, fair game 98010, tick 11620).
    #[test]
    fn an_upgraded_idlers_old_unit_still_picks_its_next_idle() {
        use crate::animation::{Animation, IDLE};
        let mut fixture = Fixture::new();
        let idle = Animation {
            start: 16,
            end: 30,
            frame_milliseconds: 100,
            loop_delay_milliseconds: 1000,
            looping: true,
            ..Animation::default()
        };
        for class in [1, 2] {
            fixture.classes[class].animations[usize::from(IDLE)] = idle;
        }
        for (waited, draws) in [(950, true), (949, false)] {
            let mut world = fixture.world(1);
            world.spawn(1, 1, 3.5, 3.5, None).unwrap();
            world.step();
            world.start_animation(0, IDLE, true);
            world.unit_mut(0).frame_milliseconds = waited;
            assert_eq!(world.step_milliseconds(), 50, "a tick at the defaults");
            world.added.ticking = true;
            world.convert_units(1, 1, 2);
            let made = world.units()[0];
            assert!(made.rebuilt && made.old_idle_due == draws, "due with {waited} ms waited");
            let before = world.random_state();
            assert_eq!(world.old_unit_turn(0), draws, "its turn");
            assert_eq!(world.random_state() != before, draws, "a draw when it is due");
            assert!(!world.old_unit_turn(0), "once");
            let after = world.units()[0];
            assert_eq!((after.animation, after.frame), (made.animation, made.frame), "unseen");
            // One whose turn was over before the upgrade leaves nothing for the next tick.
            world.unit_mut(0).old_idle_due = true;
            world.add_pending_units();
            assert!(!world.units()[0].old_idle_due, "clear between ticks");
        }
    }

    /// A building given away in play joins its new owner's towns and then, as the old unit is
    /// killed, leaves its old owner's (`ChangeUnitOwner_00638670` → `OnUnitGained`, then
    /// `OnUnitKilled` → `RemoveBuildingFromTowns_00559eca`): a two-building town losing a hull
    /// vertex deletes that vertex's point, and a town losing its last building leaves the
    /// list. Checked by the town lists and their points; outside a tick nothing leaves.
    #[test]
    fn a_building_given_away_leaves_its_old_owners_towns() {
        let mut fixture = Fixture::sized(32);
        fixture.players = 3;
        let point = usize::from(crate::start::PATH_POINT);
        fixture.classes.resize(point + 1, crate::classes::Class::default());
        fixture.classes[point].present = true;
        fixture.classes[point].hit_points = 1;
        fixture.classes[4].unit_class = 2;
        let mut world = fixture.world(1);
        world.start_towns();
        let mut spawn = |x: f32| {
            let id = world.spawn(1, 4, x, 29.5, None).unwrap();
            let index = world.index_of(id).unwrap();
            world.town_gained(index);
            index
        };
        let (first, second) = (spawn(29.5), spawn(33.5));
        assert_eq!(world.town_points().len(), 2, "a point on each end");
        let second_tile = crate::original::tile_of(&world, &world.units()[second as usize], true);
        world.added.ticking = true;
        world.set_owner(second, 2);
        assert_eq!(world.town_list(1).towns().len(), 1, "player 1 keeps its town");
        assert_eq!(world.town_list(1).towns()[0].tiles, 1, "without the tile given away");
        assert!(!world.town_point_on(1, second_tile), "its point deleted");
        assert_eq!(world.town_list(2).towns().len(), 1, "player 2 founds a town");
        world.set_owner(first, 2);
        assert!(world.town_list(1).towns().is_empty(), "the last building takes the town");
        assert!(!world.town_points().iter().any(|p| p.owner == 1), "and its points");
        assert_eq!(world.town_list(2).towns().len(), 1, "joined player 2's");
        assert_eq!(world.town_list(2).towns()[0].tiles, 2);
        world.added.ticking = false;
        assert_eq!(world.rebuilt_old_leaves_towns(first, world.units()[first as usize]), 0);
    }

    /// The new owner's town points are made before the old owner's, whose town is synced last of
    /// all, as the old unit is killed (00638670: 0062f2e5 first, its slot 24 at 00638844): of
    /// three buildings in a row the end one is given away to the owner of one beside it, whose
    /// town of two takes its first points (a lone building's has none), and the middle one
    /// becomes its old town's corner, with a point made after them.
    #[test]
    fn a_building_given_away_leaves_its_towns_last() {
        let mut fixture = Fixture::sized(32);
        fixture.players = 3;
        let point = usize::from(crate::start::PATH_POINT);
        fixture.classes.resize(point + 1, crate::classes::Class::default());
        (fixture.classes[point].present, fixture.classes[point].hit_points) = (true, 1);
        fixture.classes[4].unit_class = 2;
        let mut world = fixture.world(1);
        world.start_towns();
        let [_, middle, end] = [29.5, 32.5, 35.5].map(|x| {
            let id = world.spawn(1, 4, x, 29.5, None).unwrap();
            let index = world.index_of(id).unwrap();
            world.town_gained(index);
            index
        });
        let tile = |world: &crate::world::World<'_>, at: u32| {
            crate::original::tile_of(world, &world.units()[at as usize], true)
        };
        assert!(!world.town_point_on(1, tile(&world, middle)), "on the line, no corner");
        let beside = world.spawn(2, 4, 38.5, 29.5, None).unwrap();
        world.town_gained(world.index_of(beside).unwrap());
        assert!(!world.town_points().iter().any(|p| p.owner == 2), "a lone building, no point");
        world.added.ticking = true;
        world.set_owner(end, 2);
        assert!(world.town_point_on(1, tile(&world, middle)), "a corner now");
        let made = |owner: u8| world.town_points().iter().rposition(|p| p.owner == owner);
        assert!(made(2).unwrap() < made(1).unwrap(), "the new owner's first");
    }

    /// A building rebuilt as another class in play (a full garrison's upgrade,
    /// `ReplaceUnitWithClass_0062f192`) is gained first, its tile already in the town's set, and
    /// then the old one's kill takes the tile out: the lone building's town is gone though the
    /// building stands, as in the original, until the new unit's `AddUnit` at the tick's end
    /// founds it again.
    #[test]
    fn a_lone_building_rebuilt_in_play_leaves_its_town_until_the_ticks_end() {
        let mut fixture = Fixture::sized(32);
        fixture.classes[4].unit_class = 2;
        fixture.classes.resize(6, crate::classes::Class::default());
        fixture.classes[5] = fixture.classes[4];
        let mut world = fixture.world(1);
        world.start_towns();
        let id = world.spawn(1, 4, 29.5, 29.5, None).unwrap();
        let index = world.index_of(id).unwrap();
        world.town_gained(index);
        assert_eq!(world.town_list(1).towns().len(), 1, "a town of one building");
        world.added.ticking = true;
        world.upgrade_garrison(index, 5);
        assert!(world.units()[index as usize].alive, "the building stands");
        assert_eq!(world.units()[index as usize].class, 5, "as the next class");
        assert!(world.town_list(1).towns().is_empty(), "outside any town");
        // At the tick's end its `AddUnit` (005549d1) runs `OnBuildingCompleted` (0055c315),
        // which adds it to its owner's towns again: the town is founded anew.
        world.add_pending_units();
        world.added.ticking = false;
        assert_eq!(world.town_list(1).towns().len(), 1, "a town again at the tick's end");
        assert_eq!(world.town_list(1).towns()[0].tiles, 1, "on the building's tile");
    }

    /// A unit changing hands in play (`ChangeUnitOwner_00638670`, a trigger's) is the new
    /// owner's new unit: the new owner's next id, on the new owner's list from the tick's end.
    /// Outside a tick (a file's set-up) it keeps its id.
    #[test]
    fn a_unit_given_away_in_play_takes_the_new_owners_id() {
        let mut fixture = Fixture::new();
        fixture.players = 3;
        let mut world = fixture.world(1);
        let kept = world.spawn(1, 1, 3.5, 3.5, None).unwrap();
        let given = world.spawn(1, 1, 5.5, 3.5, None).unwrap();
        world.set_owner(0, 2);
        assert_eq!(world.units()[0].id, kept, "outside a tick, the file's id");
        world.added.ticking = true;
        world.set_owner(1, 2);
        let id = world.units()[1].id;
        assert_eq!(id >> 24, 2, "the new owner's id");
        assert!(world.index_of(given).is_none(), "the old id gone");
        assert_eq!(world.owner_list(2).count(), 1, "the new owner's at the tick's end");
        world.add_pending_units();
        world.added.ticking = false;
        assert_eq!(world.owner_list(2).count(), 2, "both on the new owner's list");
        assert!(world.owner_lists_hold());
    }
}
