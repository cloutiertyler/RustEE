//! Priests, prophets, heroes and carriers joining a group (`EECPUnitSelector`'s kind 2
//! criterion, `AddPriestsProphetsHeroes` 0049400d; `notes/computer_players.md` 5.6), read in the
//! decompilation and the disassembly of the user's `Empire Earth.exe`.
//!
//! After the group is sized, four chances are drawn in turn on the synchronized generator, each
//! against attribute 49 to 52's second value as a percentage (15, 15, 2 and the carriers'):
//! priests, prophets and heroes when the group has a land place to begin with, prophets, heroes
//! and carriers when its size is above one, carriers when it has a sea place. A chance taken,
//! and the kind allowed for the mission, draws how many in `U(1, hi)`, `hi` the attribute's
//! first value held to the land (or sea) places less one (1 when that is below 1). They are held
//! to the attribute's third value as a share of the population cap (rounded up), less those the
//! unit manager holds, has asked for and has in production. The units at hand of the kind are
//! taken first (`computer::reuse`), the last first; the rest are asked for when the buildable map
//! has the kind: the priest, the prophet, or for heroes and carriers one more draw over the
//! kind's classes. Each one takes a land (or sea) place.
//!
//! The mission test (5.6.0): a chance taken passes only for a strategy of mission kind 4 or 5, of
//! kind 0 (an attack) with the gating class's `ai_attack_use`, or of kind 1 (a defence or raid)
//! with its `ai_raid_use`; the chance is drawn whatever the mission.
//!
//! Heroes, the limited units (unit kind 27), stop at the player's limit (`+0xae8`) by the
//! computer's own count (slot 20: asked for too), outside a scenario's game (`DAT_00918819`,
//! `crate::scenario_game`). The pool's
//! classes at hand (`+0x64`, `computer::at_hand`) are asked first.

use super::intelligence::{LAND, SEA};
use super::selector::Places;
use super::{Computer, Computers};
use crate::world::World;

/// The priest and the prophet (class ids), the classes whose flags gate heroes and carriers, and
/// the unit kinds of heroes (limited units) and carriers.
pub(super) const PRIEST: u16 = 1;
pub(super) const PROPHET: u16 = 216;
const HERO_FLAGS: u16 = 165;
const CARRIER_FLAGS: u16 = 0x7e;
pub(super) const HERO_KIND: i32 = 27;
const CARRIER_KIND: i32 = 15;

/// What a join looks for: one class, or any class of a unit kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Sort {
    Class(u16),
    Kind(i32),
}

impl Sort {
    fn matches(self, world: &World<'_>, class: u16) -> bool {
        let matches = match self {
            Sort::Class(id) => class == id,
            Sort::Kind(kind) => world.class(class).is_some_and(|c| c.unit_kind == kind),
        };
        assert!(!matches || world.class(class).is_some(), "a class of the rules");
        assert!(self != Sort::Kind(0), "a kind");
        matches
    }
}

/// One kind's join: its attribute, how its units are recognized, and the movement whose places
/// it takes.
#[derive(Clone, Copy)]
struct Kind {
    attribute: usize,
    /// The class that gates the join, and whether the join needs it to exist.
    flags: u16,
    flags_required: bool,
    sort: Sort,
    place: usize,
}

const PRIESTS: Kind = Kind {
    attribute: 49,
    flags: PRIEST,
    flags_required: true,
    sort: Sort::Class(PRIEST),
    place: LAND,
};
const PROPHETS: Kind = Kind {
    attribute: 50,
    flags: PROPHET,
    flags_required: true,
    sort: Sort::Class(PROPHET),
    place: LAND,
};
const HEROES: Kind = Kind {
    attribute: 51,
    flags: HERO_FLAGS,
    flags_required: false,
    sort: Sort::Kind(HERO_KIND),
    place: LAND,
};
const CARRIERS: Kind = Kind {
    attribute: 52,
    flags: CARRIER_FLAGS,
    flags_required: false,
    sort: Sort::Kind(CARRIER_KIND),
    place: SEA,
};

/// `URandom::Generate`: a fraction in [0, 1), unstored, as `fcomp` compares it (0049407c).
fn fraction(world: &mut World<'_>) -> crate::scalar::X87 {
    let u = world.random_quotient();
    assert!((0.0..1.0).contains(&u.double()), "a fraction");
    assert!(u.double().is_finite(), "a number");
    u
}

/// Whether `class` is a caster the joins ask for: the priest, the prophet or a hero.
#[cfg(test)]
pub(super) fn caster(world: &World<'_>, class: u16) -> bool {
    let kind = world.class(class).map_or(0, |c| c.unit_kind);
    let caster = class == PRIEST || class == PROPHET || kind == HERO_KIND;
    assert!(!caster || usize::from(class) < world.rules.classes.len(), "a class of the rules");
    assert!(kind != HERO_KIND || caster, "every hero is a caster");
    caster
}

impl Computers<'_> {
    /// How many of `kind` a chance taken lets join a movement of `places` places, held to its
    /// share of the population cap less what the player holds; 0 for none.
    fn joining(
        &self,
        world: &mut World<'_>,
        computer: &Computer,
        (kind, mission): (&Kind, u8),
        places: u32,
    ) -> u32 {
        let attribute = self.attributes[kind.attribute];
        let chance = attribute.second as f32 * 0.01;
        let u = fraction(world);
        let gate = world.class(kind.flags).filter(|c| c.present);
        let allowed = match mission {
            4 | 5 => true,
            0 => gate.map_or(!kind.flags_required, |c| c.ai_attack_use),
            1 => gate.map_or(!kind.flags_required, |c| c.ai_raid_use),
            _ => false,
        };
        if u > chance || !allowed {
            return 0;
        }
        let most = i64::from(attribute.first).min(i64::from(places) - 1);
        let high = u32::try_from(most.max(1)).expect("positive");
        let wanted = world.random_integer(1, high);
        let cap = Self::training_cap(world, computer.player);
        #[allow(clippy::cast_precision_loss, reason = "a population cap")]
        let share = (attribute.third * cap as f32).clamp(0.0, 1.0e6);
        let room = u32::try_from(crate::scalar::ceiling(share)).expect("non-negative");
        let weight = |class: u16| u32::from(kind.sort.matches(world, class));
        let held = super::defense::gathered(world, computer, weight);
        assert!((1..=high).contains(&wanted), "U(1, hi)");
        let limited = kind.sort == Sort::Kind(HERO_KIND) && !world.scenario_game();
        let full = limited && held >= crate::units::LIMITED_UNITS_MAX;
        if held >= room || full {
            return 0;
        }
        let count = wanted.min(room - held);
        assert!(count > 0 && held + count <= room, "within the share of the cap");
        count
    }

    /// One kind's join. The pool's classes at hand are asked first (`computer::at_hand`): a
    /// priest or a prophet there gives its class for every place, and nobody else is asked
    /// (00494173 to 00494333, 0049445f to 00494609); a hero or a carrier there is one of the
    /// joining and takes no place (00494767 to 0049477f, 00494a0d to 00494a25). Then the units
    /// of the kind the defending groups hold, the last first, then its class for the rest.
    fn join_one(
        &self,
        world: &mut World<'_>,
        computer: &Computer,
        (kind, mission): (&Kind, u8),
        places: &mut Places<'_>,
    ) {
        let before = places.counts[kind.place];
        let mut left = self.joining(world, computer, (kind, mission), before);
        if left > 0 {
            let pooled = places.hand.take_first(|class| kind.sort.matches(world, class));
            match (pooled, kind.sort) {
                (Some(class), Sort::Class(_)) => {
                    places.selection.add(class, left);
                    places.counts[kind.place] = before.saturating_sub(left);
                    return;
                }
                (Some(class), Sort::Kind(_)) => {
                    places.selection.add(class, 1);
                    left -= 1;
                }
                (None, _) => {}
            }
        }
        for at in (0..places.defending.all().len()).rev() {
            if left == 0 {
                break;
            }
            let class = world.unit(places.defending.all()[at]).map(|u| u.class);
            if class.is_some_and(|c| kind.sort.matches(world, c)) {
                places.selection.units.push(places.defending.take(at));
                places.counts[kind.place] = places.counts[kind.place].saturating_sub(1);
                left -= 1;
            }
        }
        if left > 0 {
            let class = match kind.sort {
                Sort::Class(id) => places.map.holds(id).then_some(id),
                Sort::Kind(of) => places.map.pick(world, of),
            };
            if let Some(class) = class {
                places.selection.add(class, left);
                places.counts[kind.place] = places.counts[kind.place].saturating_sub(left);
            }
        }
        assert!(places.counts[kind.place] <= before, "the joins only take places");
        assert!(kind.place == LAND || kind.place == SEA, "nobody flies");
    }

    /// The joins of a group of mission kind `mission` (`FUN_0049400d`), in turn.
    pub(super) fn join_casters(
        &self,
        world: &mut World<'_>,
        computer: &Computer,
        mission: u8,
        places: &mut Places<'_>,
    ) {
        let before = places.selection.count;
        // Without a land place to begin with the walk goes straight to the carriers (00494066).
        if places.counts[LAND] >= 1 {
            self.join_one(world, computer, (&PRIESTS, mission), places);
            if places.size > 1 {
                self.join_one(world, computer, (&PROPHETS, mission), places);
                self.join_one(world, computer, (&HEROES, mission), places);
            }
        }
        if places.counts[SEA] > 0 && places.size > 1 {
            self.join_one(world, computer, (&CARRIERS, mission), places);
        }
        assert!(places.selection.count <= before + 6, "a class for each join, two for a kind");
        assert!(computer.player != 0, "a computer player");
    }
}
