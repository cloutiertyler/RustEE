//! Two worlds compared field by field, saved or derived: a loaded save must hold exactly what
//! unbroken play holds at the same tick (`crate::save`), its derived indexes and caches
//! included, so that nothing it rebuilds can steer play elsewhere later.
//!
//! The fields compared are those that decide later play, as `crate::world::fields` lists them
//! for this and for the digest (`crate::digest`), each exactly; what a field leaves out (what
//! lies past a list's length, where a run lies in its arena, the order of a table looked up by
//! key) is said where it is read. One thing is compared here alone: the civilization timer's
//! flags, which a save keeps for the host that loads it, though the timer decides nothing in the
//! world of any other peer.

use crate::world::World;
use crate::world::fields::{Field, See, see};
use core::fmt::Debug;

/// Hands `report` each field of `a` that differs from `b`'s, with the slot it differs at
/// (the unit's or the player's; 0 for a field with none). Returns how many differ.
pub fn differences(a: &World<'_>, b: &World<'_>, report: &mut dyn FnMut(&'static str, u32)) -> u32 {
    values_apart(a, b, &mut |field, _| report(field.name, field.slot)) + timer_apart(a, b, report)
}

/// What [`differences`] holds beside the fields both worlds list: the civilization timer.
fn timer_apart(a: &World<'_>, b: &World<'_>, report: &mut dyn FnMut(&'static str, u32)) -> u32 {
    let mut differ = Counted { report, count: 0 };
    let timer = |world: &World<'_>| world.civilization_timer.flags();
    differ.check("civilization timer", 0, timer(a) == timer(b));
    let count = differ.count;
    assert!(count < u32::MAX, "a bounded count");
    assert!(a.units.len() == b.units.len() || count > 0, "tables of one shape compared");
    count
}

/// A field that differs: its name, and the slot it differs at (the unit's or the player's).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Apart {
    pub name: &'static str,
    pub slot: u32,
}

/// Hands `report` each field that decides later play and differs, with both values as they
/// print: a tool's way to say how far apart they are. Returns how many differ.
pub fn values_apart(
    a: &World<'_>,
    b: &World<'_>,
    report: &mut dyn FnMut(Apart, [&dyn Debug; 2]),
) -> u32 {
    let mut differ = Differ { report, count: 0 };
    see([a, b], &mut differ);
    let count = differ.count;
    assert!(count < u32::MAX, "a bounded count");
    assert!(a.tick() == b.tick() || count > 0, "the tick is a field");
    count
}

/// Reports the fields that differ with their values, and counts them.
struct Differ<'r> {
    report: &'r mut dyn FnMut(Apart, [&dyn Debug; 2]),
    count: u32,
}

/// Reports what [`timer_apart`] holds, and counts it.
struct Counted<'r> {
    report: &'r mut dyn FnMut(&'static str, u32),
    count: u32,
}

impl Counted<'_> {
    /// Checks one field: `same` or a report.
    fn check(&mut self, field: &'static str, slot: u32, same: bool) {
        if !same {
            self.count += 1;
            (self.report)(field, slot);
        }
        assert!(same || self.count > 0, "a difference is counted");
    }
}

impl See<2> for Differ<'_> {
    fn field<T: Debug + PartialEq>(&mut self, field: Field, values: [T; 2]) {
        let [a, b] = values;
        if a != b {
            self.count += 1;
            (self.report)(Apart { name: field.name, slot: field.slot }, [&a, &b]);
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    extern crate std;
    use super::*;
    use crate::computer::{ATTRIBUTE_COUNT, Attribute, Computers, Difficulty, Roster};
    use crate::world::tests::Fixture;
    use std::vec::Vec;

    /// The computer players' attributes for the skirmish: the defaults
    /// `notes/computer_players.md` 2.3 gives, every activity on and the first attack early.
    pub(crate) fn attributes() -> [Attribute; ATTRIBUTE_COUNT] {
        let mut a = [Attribute::default(); ATTRIBUTE_COUNT];
        let rows: [(usize, i32, i32, f32); 26] = [
            (1, 1, 1, 0.0),
            (2, 290, 30, 0.0),
            (3, 0, 0, 0.45),
            (6, 14, 17, 0.0),
            (19, 0, 299, 0.0),
            (11, 80, 110, 200.0),
            (12, 60, 40, -1.0),
            (13, 100, 100, -1.0),
            (87, 30, 60, -1.0),
            (7, 140, 90, 0.0),
            (28, 50, 70, 0.0),
            (29, 150, 75, 0.0),
            (64, 100, 0, 0.0),
            (65, 30, 0, 0.0),
            (66, 9, 0, 0.0),
            (68, 30, 0, 0.0),
            (106, 1, 3, 0.0),
            (92, 0, 0, 2.4),
            (93, 0, 0, 0.6),
            (98, 70, 90, 140.0),
            (14, 36, 0, 0.0),
            (97, 600, 400, 200.0),
            (67, -1, -1, 100.0),
            (96, 100, 100, 0.0),
            (55, 200, 0, 0.0),
            (59, 300, 0, 0.0),
        ];
        for (id, first, second, third) in rows {
            a[id] = Attribute { first, second, third };
        }
        for (id, value) in [(56, 1), (57, 200), (58, 1), (60, 120), (61, 80), (62, 1), (63, 120)] {
            a[id] = Attribute { first: value, second: 0, third: 0.0 };
        }
        a
    }

    /// Two computer players at war on a small map, each with a town, citizens and soldiers, the
    /// skirmish of `computer`'s save tests: saved at several cuts and loaded into a fresh world,
    /// the loaded world equals the unbroken one field by field ([`differences`]), at the load and
    /// after each of the next forty ticks, once what a load builds afresh is rebuilt in the
    /// unbroken one (`crate::save::rebuild_derived`).
    #[test]
    fn a_loaded_skirmish_is_the_world_it_left() {
        let attributes = attributes();
        let roster = Roster {
            citizen: 2,
            town_center: 4,
            house: None,
            barracks: None,
            soldiers: [Some(1), None, None, None],
        };
        let fixture = || {
            let mut fixture = Fixture::sized(16);
            fixture.players = 3;
            fixture
        };
        for cut in [1u32, 600, 1300, 2500] {
            let mut played = fixture();
            let mut world = played.world(23);
            world.set_war(1, 2, true);
            world.set_war(2, 1, true);
            for (player, x, toward) in [(1u8, 9.5f32, 2.0f32), (2, 22.5, -2.0)] {
                world.spawn(player, 4, x, 16.5, None).unwrap();
                world.spawn(player, 2, x - toward, 16.5, None).unwrap();
                for y in [13.5f32, 14.5, 18.5, 19.5] {
                    world.spawn(player, 1, x + toward, y, None).unwrap();
                }
                world.set_stockpile(player, [0, 0, 1000, 1000, 1000, 1000, 1000]);
            }
            for y in [14.5f32, 15.5, 17.5] {
                world.spawn(0, 3, 16.5, y, None).unwrap();
            }
            let mut computers =
                Computers::new(&world, 0b110, &attributes, roster, Difficulty::Medium);
            for _ in 0..cut {
                world.step_with(&mut |w| computers.step(w));
            }
            for _ in 0..200 {
                if world.paths().queue().is_empty() {
                    break;
                }
                world.step_with(&mut |w| computers.step(w));
            }
            assert!(world.paths().queue().is_empty(), "a tick with no search waiting");
            let mut bytes = std::vec![0u8; 1 << 22];
            let length = crate::save::save(&world, &mut bytes).unwrap() as usize;
            crate::save::rebuild_derived(&mut world);
            let mut other = fixture();
            let mut loaded = other.world(1);
            crate::save::load(&mut loaded, &bytes[..length]).unwrap();
            let mut again = Computers::new(&loaded, 0b110, &attributes, roster, Difficulty::Medium);
            for after in 0..=40 {
                if after > 0 {
                    world.step_with(&mut |w| computers.step(w));
                    loaded.step_with(&mut |w| again.step(w));
                }
                let mut fields = Vec::new();
                differences(&world, &loaded, &mut |field, slot| fields.push((field, slot)));
                assert_eq!(fields, [], "cut at {cut}, {after} ticks after loading");
            }
            assert!(world.unit_count > 13, "the players trained units");
        }
    }
}
