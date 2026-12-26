//! Object effects that act on each listed unit one by one (`notes/triggers.md` 4.1): kill and
//! remove (3, 4), change owner (9), rename (10) and face (11), and the class an object stands
//! for when it has no units (`EESMObject::PickUnitClass_005b636a`).

use super::{CHAIN_DEPTH_MAX, Effect, Pick, Triggers};
use crate::units::Killed;
use crate::world::World;

/// The class the change-owner sort puts after every other (`CompareUnitsForTransfer_005acb49`).
const TRANSFERRED_LAST: u16 = 0x2a;
/// One degree in radians (`DAT_00830798`, and the facing tolerance `DAT_00830794`).
const DEGREE: f32 = f32::from_bits(0x3c8e_fa35);
/// The action a unit must be in to be turned by a facing effect (Idle).
const IDLE: u32 = crate::behavior::action::IDLE as u32;

const _: () = assert!(DEGREE > 0.017 && DEGREE < 0.018, "pi over 180");

impl Triggers<'_> {
    /// The object's units as the effects that do not resolve a frozen object read them: a
    /// frozen object's living members as stored (its tests unapplied, so nothing drawn), any
    /// other object resolved.
    fn members_or_resolved(&mut self, object: u32, world: &mut World<'_>) -> u32 {
        let frozen = self.storage.objects.get(crate::map::index(object)).is_some_and(|o| o.frozen);
        let listed = if frozen {
            self.living_members::<0>(object, world)
        } else {
            self.resolve(object, world).1
        };
        assert!(crate::map::index(listed) <= self.storage.scratch.len(), "listed in the scratch");
        assert!(!frozen || listed <= self.storage.objects[crate::map::index(object)].members.count);
        listed
    }

    /// Object kinds 3 and 4 (`EESMEffect::DestroyObjectUnits_005af26f`, with 1 and 0): every
    /// living unit of the object is killed through its slot 24 (`Kill`): kind 3 animated, so it
    /// dies and leaves its body to decay; kind 4 at once (straight to Dead, which queues it
    /// for deletion), leaving none. A simple unit, such as a tree, has no body either way and is
    /// queued for delete, so it no longer blocks. A frozen object is not resolved first.
    pub(super) fn destroy(&mut self, effect: &Effect, world: &mut World<'_>) {
        assert!(matches!(effect.kind, 3 | 4), "kill or remove");
        if crate::map::index(effect.object) >= self.storage.objects.len() {
            return;
        }
        let listed = self.members_or_resolved(effect.object, world);
        for at in 0..listed {
            let position = self.storage.scratch[crate::map::index(at)];
            let unit = world.units()[crate::map::index(position)];
            if !unit.alive || unit.hit_points == 0 {
                continue;
            }
            // A simple unit has no body whichever it is (`World::kill_alone_as`).
            let how = if effect.kind == 3 { Killed::Dying } else { Killed::Gone };
            world.remove_as(position, how);
            assert!(!world.units()[crate::map::index(position)].alive, "killed");
        }
        assert!(listed <= u32::try_from(self.storage.scratch.len()).unwrap_or(u32::MAX));
    }

    /// Object kind 9 (`EESMEffect::SetObjectOwner` 005acc11): the object is resolved, its
    /// living units sorted (class 0x2a last, then by id, highest first:
    /// `CompareUnitsForTransfer_005acb49`), and for each one in turn the owner spec names one
    /// player (`FUN_005a23f6` with 1, so a drawn spec draws again for every unit); an any-spec
    /// (-1) or the world gives nobody the unit.
    pub(super) fn change_owner(&mut self, effect: &Effect, world: &mut World<'_>) {
        assert_eq!(effect.kind, 9, "change owner");
        if crate::map::index(effect.object) >= self.storage.objects.len() {
            return;
        }
        // Both walks ask for 1 hit point at least (005acc11), so one standing with none, which a
        // change of owner may leave, never changes hands again.
        let gives = |unit: &crate::units::Unit| unit.alive && unit.hit_points > 0;
        let (_, listed) = self.resolve(effect.object, world);
        let mut living = 0usize;
        for at in 0..crate::map::index(listed) {
            let position = self.storage.scratch[at];
            if gives(&world.units()[crate::map::index(position)]) {
                self.storage.scratch[living] = position;
                living += 1;
            }
        }
        let units = world.units();
        let key = |position: &u32| {
            let unit = &units[crate::map::index(*position)];
            (unit.class == TRANSFERRED_LAST, core::cmp::Reverse(unit.id))
        };
        // Ids are unique, so the original's unstable sort has one result.
        self.storage.scratch[..living].sort_unstable_by_key(key);
        for at in 0..living {
            let position = self.storage.scratch[at];
            if !gives(&world.units()[crate::map::index(position)]) {
                continue;
            }
            let players = self.players(effect.owner_players, world, Pick::One);
            let owner = if players.any { None } else { players.iter().next() };
            if let Some(owner) = owner.filter(|o| *o != 0) {
                world.set_owner(position, owner);
                assert_eq!(world.units()[crate::map::index(position)].owner, owner);
            }
        }
        assert!(living <= crate::map::index(listed), "the living of those listed");
    }

    /// Object kind 10 (`EESMEffect::SetObjectName_005ac64e`): an object that is frozen, tests
    /// anything or has a parent is resolved; one listing units renames, for each living one,
    /// its class for its owner (`class_names`), and one with an empty list renames, for each player
    /// its owner spec names (one, drawn, as effects name them), the class the object stands for
    /// (with its draw). A dynamic object with no tests keeps its last listing in the original;
    /// the port keeps none, so it names by class.
    pub(super) fn rename(&mut self, (index, effect): (u32, &Effect), world: &mut World<'_>) {
        assert_eq!(effect.kind, 10, "rename");
        let Some(object) = self.storage.objects.get(crate::map::index(effect.object)).copied()
        else {
            return;
        };
        let tested = object.frozen
            || object.area_test != 0
            || object.attribute_test != 0
            || object.proximity_test != 0
            || object.selection_test != 0
            || object.action_test != 0
            || object.visibility_test != 0
            || object.parent != 0;
        let listed = if tested { self.resolve(effect.object, world).1 } else { 0 };
        // A list the object keeps is not emptied of units that are gone: `Resolve` (005b5cae)
        // erases only from a list it has just made, so one of the dead alone still names none.
        let members = self.storage.objects[crate::map::index(effect.object)].members;
        let kept = !object.dynamic || object.frozen;
        if kept && members.count > 0 {
            for at in members.range() {
                let unit = world.unit(self.storage.members[at]).copied();
                if let Some(unit) = unit.filter(|u| u.hit_points > 0) {
                    self.name_class(unit.owner, unit.class, index);
                }
            }
            return;
        }
        for at in 0..listed {
            let position = self.storage.scratch[crate::map::index(at)];
            let unit = world.units()[crate::map::index(position)];
            if unit.hit_points > 0 {
                self.name_class(unit.owner, unit.class, index);
            }
        }
        if listed > 0 {
            return;
        }
        let players = self.players(object.owner_players, world, Pick::One);
        let mut named = 0u32;
        for player in players.iter() {
            if let Some(class) = self.pick_unit_class(effect.object, world) {
                self.name_class(player, class, index);
                named += 1;
            }
        }
        assert!(listed == 0, "a listing names its own units' classes");
        assert!(crate::map::index(named) <= crate::world::PLAYER_COUNT_MAX, "a class a player");
    }

    /// Object kind 11 (`EESMEffect::FaceObject_005aee9a`): the object is resolved, and each
    /// living unit with no goal or idle (`+0x1f0`, its action `+0x24` 5000) that can turn (its
    /// angular speed above 0, its group's when the group keeps formation, `FUN_0054a4e7`) and
    /// faces at least a degree away from `+0x14c` degrees (compared without wrapping, as the
    /// original subtracts) is turned to it. Where it faces is read from its transformation's first
    /// column (`UMArcTan2(+0x140, +0x130)`, 005aefab to 005aefc1, on the stack), which a pitch and
    /// a roll together turn from its yaw. With `+0x190` it is set facing at once; without, it
    /// turns in place: its goal queue emptied (`FUN_005eae25(0)`), a location goal at its own
    /// position pushed (`FUN_00614d47(translation, 1, 1, 1, yaw, 0, 0)`: the player's,
    /// no-engage, the facing required), and PrepareToMove (8000) entered, which finds it there
    /// and turns it. A unit no script drives keeps no goal, so it does not turn in place
    /// **[port]**.
    pub(super) fn face(&mut self, effect: &Effect, world: &mut World<'_>) {
        assert_eq!(effect.kind, 11, "face");
        if crate::map::index(effect.object) >= self.storage.objects.len() {
            return;
        }
        let (_, listed) = self.resolve(effect.object, world);
        #[allow(clippy::cast_precision_loss, reason = "the original converts the word to float")]
        let wanted = effect.attribute_value as f32 * DEGREE;
        for at in 0..listed {
            let unit =
                world.units()[crate::map::index(self.storage.scratch[crate::map::index(at)])];
            let turns = world.rates_of(&unit).max_angular_velocity > 0.0;
            // A unit with a goal turns only while idle (`+0x1f0`, its action `+0x24`).
            let busy = unit.goal.is_some() && u32::from(unit.action) != IDLE;
            if !unit.alive || unit.hit_points == 0 || !turns || busy {
                continue;
            }
            let rows = world.placement(&unit);
            let facing = rts_engine::trig::arc_tan2(rows[4], rows[0]);
            if (wanted - facing).abs() < DEGREE {
                continue;
            }
            if effect.attribute_percent {
                assert!(world.face(unit.id, wanted), "a listed unit exists");
            } else if unit.action != 0 {
                let index = self.storage.scratch[crate::map::index(at)];
                turn_in_place(world, index, wanted);
            }
        }
        assert!(wanted.is_finite(), "degrees are finite");
    }

    /// The class an object stands for (`EESMObject::PickUnitClass_005b636a`): a parent's, when
    /// it has one (a frozen parent's first member's class, else the parent's own pick); else
    /// its unit type; else one drawn (`URandom`, 0 to n − 1) among the classes its type filter
    /// admits, in class order, never of unit classes 9, 11, 12 or 20 (`types::admitted`).
    /// `None` for none.
    pub(super) fn pick_unit_class(&mut self, index: u32, world: &mut World<'_>) -> Option<u16> {
        let mut current = index;
        for _ in 0..CHAIN_DEPTH_MAX {
            let object = *self.storage.objects.get(crate::map::index(current))?;
            let parent = self.storage.objects.get(crate::map::index(object.parent)).copied();
            match parent {
                Some(parent_object) if object.parent != 0 && !parent_object.frozen => {
                    current = object.parent;
                    continue;
                }
                Some(parent_object) if object.parent != 0 => {
                    let members = parent_object.members;
                    let first = (members.count > 0)
                        .then(|| self.storage.members[crate::map::index(members.first)])?;
                    return world.unit(first).map(|u| u.class);
                }
                _ => {}
            }
            if object.unit_type != 0 {
                return u16::try_from(object.unit_type).ok();
            }
            return draw_class(world, object.type_filter);
        }
        None
    }
}

/// One class drawn among the classes the type filter admits, in class order; no draw when
/// none is.
fn draw_class(world: &mut World<'_>, filter: u32) -> Option<u16> {
    let classes = u16::try_from(world.rules.classes.len().min(crate::classes::CLASS_COUNT_MAX))
        .expect("classes are counted in u16");
    let count = (0..classes).filter(|c| super::types::admitted(world, filter, *c)).count();
    let count = u32::try_from(count).ok().filter(|n| *n > 0)?;
    let drawn = world.random_integer(0, count - 1);
    let class = (0..classes)
        .filter(|c| super::types::admitted(world, filter, *c))
        .nth(crate::map::index(drawn))?;
    assert!(drawn < count, "drawn among them");
    assert!(super::types::admitted(world, filter, class), "an admitted class");
    Some(class)
}

/// The turn in place of object kind 11 without `+0x190` (005aef9b..005af01d) for the scripted
/// unit `index`: its goal queue advanced (005af03e) and a location goal at its own position pushed, the
/// player's, no-engage, facing `yaw` required, then PrepareToMove (8000) entered.
fn turn_in_place(world: &mut World<'_>, index: u32, yaw: f32) {
    use crate::behavior::{Facing, Goal, Point, Target, action};
    let unit = world.units()[crate::map::index(index)];
    assert!(unit.action != 0, "a scripted unit keeps a goal");
    let point = [unit.x, unit.y, unit.z];
    let tile = crate::group_move::goal_tile(world.map(), point);
    let facing = Facing::new(yaw, true);
    let exact = Point::exact(point[0], point[1], point[2]);
    let target = Target::Location { x: tile.0, y: tile.1, point: exact, facing };
    world.advance_and_push(index, Goal { target, player: true, attempts: 0 });
    world.enter(index, action::PREPARE_TO_MOVE);
    let now = world.units()[crate::map::index(index)];
    assert!(!now.alive || now.goal.is_some() || now.action != action::PREPARE_TO_MOVE);
}

#[cfg(test)]
mod tests {
    use crate::triggers::Effect;
    use crate::triggers::to_area::tests::{on_a_slope, with_members};

    /// A unit leaning both ways is compared by its first column (005aefab), not by its yaw: told
    /// to face what that reads, to the degree, it stays as it is, and told to face the very yaw it
    /// has it is turned to it. A unit on flat ground does the opposite.
    #[test]
    fn a_leaning_unit_is_compared_by_the_axis_it_shows() {
        for leaning in [true, false] {
            let mut fixture = on_a_slope(5);
            fixture.classes[1].maximum_angular_velocity = 0.5;
            if !leaning {
                fixture.shape(|_, _| 0.0);
            }
            let mut world = fixture.world(3);
            let id = world.spawn(1, 1, 5.5, 5.5, None).unwrap();
            let yaw = 115.0 * super::DEGREE;
            let index = world.index_of(id).unwrap();
            world.unit_mut(index).yaw = yaw;
            let shown = crate::exit_spot::facing_back(&world.placement(world.unit(id).unwrap()));
            assert_eq!((shown - yaw).abs() > 2.0 * super::DEGREE, leaning, "apart: {shown}");
            // Within half a degree of what it shows, and its own yaw.
            for (degrees, by_axis) in [((shown / super::DEGREE).round(), true), (115.0, false)] {
                world.unit_mut(index).yaw = yaw;
                #[allow(
                    clippy::cast_possible_truncation,
                    clippy::cast_sign_loss,
                    reason = "degrees"
                )]
                let attribute_value = degrees as u32;
                let effect = Effect {
                    category: 1,
                    kind: 11,
                    object: 1,
                    attribute_value,
                    attribute_percent: true,
                    ..Effect::default()
                };
                // A hair off its yaw, so that being set to face it shows.
                let before = yaw + 0.25 * super::DEGREE;
                world.unit_mut(index).yaw = before;
                with_members([id], |triggers| triggers.face(&effect, &mut world));
                let stays = world.unit(id).unwrap().yaw == before;
                assert_eq!(stays, by_axis || !leaning, "leaning {leaning}, by axis {by_axis}");
            }
        }
    }
}
