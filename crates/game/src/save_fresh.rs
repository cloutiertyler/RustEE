//! The entries a saved game in the original's format needs for the units play made
//! (`crate::original::save_players`): the file the game started from holds none for them, and
//! often none of their class to copy, as when a player trains its first tank. So each gets the
//! entry the original writes for a unit its class has just made (`scenario::fresh`), over which
//! the save then writes the unit's own state as it does over any entry of the file
//! (`scenario::rewrite`, `crate::save_record`).

use crate::units::{Unit, is_building, is_complex};
use crate::world::World;
use scenario::fresh::{Fresh, FreshComplex};

/// The Airport's object, which makes four goal queues (`EEUnitClass_cpp_00620eed`: by the
/// object, then the unit class).
const AIRPORT: u16 = 0x42;
/// Two more objects that make two, as buildings and airplanes do (the same).
const TWO_QUEUES: [u16; 2] = [0x7e, 0x7f];
/// The unit class whose units make two goal queues besides the airplanes'.
const BUILDING: i32 = 2;
/// The gate's object.
const GATE: u16 = 0x167;

impl World<'_> {
    /// Whether a unit leaves no entry in the original's saved game: one deleted, or dead with
    /// neither a body nor, for a felled tree, anything left to gather. One that died off the map
    /// keeps its body there for good (`crate::tick`), and NeoEE's files hold such. So they do a
    /// complex unit that is Dead and waits for the tick's deletions ([`World::queued_dead`]).
    pub(crate) fn leaves_no_entry(&self, unit: &Unit) -> bool {
        let gone =
            unit.deleted || (unit.corpse == 0 && unit.amount == 0 && !self.queued_dead(unit));
        assert!(!gone || unit.deleted || unit.corpse == 0, "nothing lies there");
        !unit.alive && gone
    }

    /// Whether `unit` is a complex unit in Dead (6003), queued for delete (`+0x28`,
    /// `RTSPlayer::QueueUnitForDelete` 0055fd76) and still on its player's list: a message
    /// killed it since the last physics tick, or a file held it so.
    pub(crate) fn queued_dead(&self, unit: &Unit) -> bool {
        let dead = !unit.alive && unit.corpse == 0 && unit.action == crate::death::DEAD;
        let queued = dead && !unit.deleted && is_complex(self.class_of(unit), unit.class);
        assert!(!queued || !unit.alive, "only the dead");
        assert!(!queued || !unit.deleted, "and not deleted yet");
        queued
    }

    /// The fresh entry of unit `unit`, one play made, with the links of its chain (a gate's
    /// parts), which no later step of the save writes.
    pub(crate) fn fresh_entry(&self, unit: &Unit) -> Fresh {
        let kind = self.kind(unit.owner, unit.class);
        let resourceful = crate::units::made_holding(kind) && kind.resource_type > 0;
        let amount = i32::try_from(kind.resource_amount).unwrap_or(i32::MAX);
        let resource =
            if resourceful { (kind.resource_type.unsigned_abs(), amount) } else { (0, 0) };
        let complex = is_complex(kind, unit.class).then(|| self.fresh_complex(unit));
        let fresh = Fresh { class_id: u32::from(unit.class), resource, complex };
        assert!(fresh.complex.is_none_or(|c| c.queues >= 1), "a goal queue at least");
        assert!(fresh.resource.1 >= 0, "an amount");
        fresh
    }

    /// The complex part of [`World::fresh_entry`].
    fn fresh_complex(&self, unit: &Unit) -> FreshComplex {
        let kind = self.kind(unit.owner, unit.class);
        let building = is_building(kind);
        let base = &self.rules.classes[usize::from(unit.class)];
        let queues = match unit.class {
            AIRPORT => 4,
            class if TWO_QUEUES.contains(&class) => 2,
            // Unit class 2 (`EEUCBuilding`) and 3 (`EEUCAirplane`) alone: the other kinds of
            // building (walls, towers, fortresses) make one.
            _ if kind.unit_class == BUILDING
                || kind.unit_class == crate::air_dispatch::AIRPLANE =>
            {
                2
            }
            _ => 1,
        };
        // Facing +y: the record's own step turns it, and keeps the heading with the turn.
        let mut transform = [0.0f32; 16];
        (transform[0], transform[5], transform[10], transform[15]) = (1.0, 1.0, 1.0, 1.0);
        // One off the map stands at (-10000, -10000), its height kept (`TakeUnitOffMap_005ef8a8`,
        // whose 005f033a writes the transformation's place with the tile). NeoEE reads it back
        // and leaves it there; the port's own place for it is its carrier's.
        let [x, y, z] = unit.place_seen();
        (transform[3], transform[7], transform[11]) = (x, y, z);
        let turrets = self.turrets.map_or(0, |table| table.of(kind.graphic).len());
        let gate = unit.class == GATE;
        // The file's word for none is -1, and the unit of id 0 is named as any other.
        let link = |link: u32| crate::chains::linked_id(link).unwrap_or(u32::MAX);
        let behavior = u32::try_from(kind.unit_behavior).ok().filter(|b| *b < 8).unwrap_or(8);
        let graphic = crate::animation::GRAPHIC_INDEX[usize::from(unit.animation)];
        assert!((1..=scenario::fresh::QUEUES_MAX).contains(&queues), "a class's queues");
        assert!(transform.iter().all(|v| v.is_finite()), "a place");
        FreshComplex {
            transform,
            scale: unit.scale,
            animation: (
                u32::from(graphic),
                u32::from(unit.frame),
                unit.frame_milliseconds,
                unit.animation_held,
            ),
            turrets: u32::try_from(turrets).expect("a few turrets"),
            bob_phase: unit.attitude.bob_phase,
            speed_floor: crate::save_record::speed_floor(0.0, base).max(0.0),
            building,
            reload_milliseconds: unit.reload_milliseconds,
            transport_capacity: i32::try_from(kind.transport_capacity).unwrap_or(i32::MAX),
            heal_search_seconds: unit.heal_search,
            ammunition: unit.ammunition,
            stance: u8::from(!unit.undeletable),
            garrison_ratio: 0.0,
            queues,
            mana: (0.0, unit.mana_milliseconds),
            cloaked: unit.cloaked,
            gate,
            behavior,
            water_mode: i32::from(unit.water_mode),
            chain: (link(unit.container), link(unit.next)),
            runway: self.saved_runway(unit),
            holder: u32::MAX,
            action: scenario::fresh::IDLE_ACTION,
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::missiles::OFF_MAP;
    use crate::world::tests::Fixture;

    /// A unit's transformation is written where NeoEE keeps it: at the unit on the map, and at
    /// (-10000, -10000) with its own height off it (`TakeUnitOffMap_005ef8a8`), wherever the port
    /// has it follow its carrier. Checked on the entry of one unit before and after it is taken
    /// off the map.
    #[test]
    fn a_held_unit_is_written_off_the_map() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(3);
        let rider = world.spawn(1, 1, 8.5, 6.5, None).unwrap();
        let index = world.index_of(rider).unwrap();
        world.unit_mut(index).z = 0.75;
        for (held, place) in [(false, [8.5, 6.5, 0.75]), (true, [OFF_MAP, OFF_MAP, 0.75])] {
            world.unit_mut(index).held = held;
            let written = world.fresh_entry(&world.units()[crate::map::index(index)]);
            let m = written.complex.expect("a complex unit").transform;
            assert_eq!([m[3], m[7], m[11]], place, "held: {held}");
        }
    }
}
