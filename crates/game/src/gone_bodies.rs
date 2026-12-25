//! The old bodies of units rebuilt under a new id, for as long as somebody still names them.
//!
//! `ReplaceUnitWithClass_0062f192` makes a new unit and kills the old one, whose complex part
//! lives on while anything holds a counted reference to it: a projectile its launcher
//! (`+0x1e0`), and a unit its last attacker (`+0x1dc`), which the tick's swaps leave alone
//! (00547025). `TakeDamage` (006173b2 to 006173ef) asks nothing of the launcher's life, so a
//! victim struck by a shell whose launcher a tech rebuilt in flight remembers the old body. What
//! it does next reads that body where it fell, its removal leaving its tile and its place
//! (`EEUnit::RemoveFromWorld` 0061637d writes neither): `RunFromAttacker` (0062371e) runs from
//! its tile (0045049e), and the retaliation tests read its place, its class and its zone.
//!
//! The port rebuilds a unit in its slot and gives it the new id at once (`crate::rebuilt`), so
//! the old id finds nobody. Until the tick's end [`World::unit_or_replaced`] reads the old unit
//! back from its pair. A garrison's goal may go on naming the building it was made for too
//! (`crate::behavior::Target::Garrison`). Here the bodies still named then are kept, and
//! [`World::body_named`]
//! reads either. A unit that died without being rebuilt stays in the table, its own body.

use crate::behavior::{Goal, Target};
use crate::rally::Rally;
use crate::units::Unit;
use crate::world::World;

/// The most bodies kept: as many as one tick's swaps **[port: past this the game stops; the
/// original has no bound]**.
pub(crate) const BODIES_MAX: usize = crate::unit_swaps::SWAPS_MAX;
/// A body's words in a save.
pub(crate) const WORDS: usize = 4;

/// An old unit's body: whose it was, of what class, and where it stood.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Body {
    id: u32,
    class: u16,
    owner: u8,
    /// Whether it was aboard another unit, off the map.
    held: bool,
    x: f32,
    y: f32,
}

impl Body {
    fn of(unit: &Unit) -> Body {
        assert!(!unit.alive, "an old unit is dead");
        assert!(unit.x.is_finite() && unit.y.is_finite(), "a place");
        let Unit { id, class, owner, held, x, y, .. } = *unit;
        Body { id, class, owner, held, x, y }
    }

    /// The unit as it lies: dead, deleted, with no goal.
    fn unit(&self) -> Unit {
        let Body { id, class, owner, held, x, y } = *self;
        let unit =
            Unit { id, class, owner, held, x, y, alive: false, deleted: true, ..Unit::default() };
        assert_eq!(unit.hit_points, 0, "dead");
        assert!(!unit.goal.is_some(), "its goals went with it");
        unit
    }

    pub(crate) fn words(&self) -> [u32; WORDS] {
        let whose = u32::from(self.class) | u32::from(self.owner) << 16;
        assert!(whose >> 24 == 0, "a class and a player");
        [self.id, whose | u32::from(self.held) << 24, self.x.to_bits(), self.y.to_bits()]
    }

    /// The body [`Body::words`] wrote; none of words that say no body.
    pub(crate) fn from_words([id, whose, x, y]: [u32; WORDS], classes: usize) -> Option<Body> {
        let class = u16::try_from(whose & 0xffff).expect("masked");
        let owner = u8::try_from(whose >> 16 & 0xff).expect("masked");
        let held = match whose >> 24 {
            0 => false,
            1 => true,
            _ => return None,
        };
        let (x, y) = (f32::from_bits(x), f32::from_bits(y));
        let sound = usize::from(class) < classes
            && usize::from(owner) < crate::world::PLAYER_COUNT_MAX
            && [x, y].iter().all(|at| at.is_finite() && at.abs() <= 1.0e6);
        let body = Body { id, class, owner, held, x, y };
        assert!(!sound || body.words()[0] == id, "the words again");
        sound.then_some(body)
    }
}

/// The bodies kept, in the order they fell.
#[derive(Clone, Copy, Debug)]
pub(crate) struct GoneBodies {
    kept: [Body; BODIES_MAX],
    count: u16,
}

impl GoneBodies {
    const NOBODY: Body = Body { id: 0, class: 0, owner: 0, held: false, x: 0.0, y: 0.0 };
    #[allow(clippy::large_stack_arrays, reason = "built once, as part of the world")]
    pub(crate) const EMPTY: GoneBodies = GoneBodies { kept: [Self::NOBODY; BODIES_MAX], count: 0 };

    /// Forgets every body.
    pub(crate) fn clear(&mut self) {
        self.count = 0;
        assert!(self.all().is_empty(), "none kept");
    }

    /// Lets go the bodies whose place in `held` is false; the others close up in their order.
    fn keep(&mut self, held: &[bool; BODIES_MAX]) {
        let mut count = 0;
        for (at, held) in held.iter().enumerate().take(usize::from(self.count)) {
            if *held {
                self.kept[count] = self.kept[at];
                count += 1;
            }
        }
        assert!(count <= usize::from(self.count), "none came");
        self.count = u16::try_from(count).expect("at most the table's");
        assert_eq!(self.all().len(), count, "those held");
    }

    pub(crate) fn all(&self) -> &[Body] {
        assert!(usize::from(self.count) <= BODIES_MAX, "a bounded table");
        let all = &self.kept[..usize::from(self.count)];
        assert_eq!(all.len(), usize::from(self.count), "every body kept");
        all
    }

    /// Keeps `body` too; whether none of its id was.
    pub(crate) fn push(&mut self, body: Body) -> bool {
        let count = usize::from(self.count);
        if self.find(body.id).is_some() {
            return false;
        }
        assert!(count < BODIES_MAX, "room for a body");
        self.kept[count] = body;
        self.count += 1;
        assert_eq!(self.find(body.id), Some(count), "the last of them");
        assert!(usize::from(self.count) <= BODIES_MAX, "a bounded table");
        true
    }

    fn find(&self, id: u32) -> Option<usize> {
        let at = self.all().iter().position(|body| body.id == id);
        assert!(at.is_none_or(|at| at < BODIES_MAX), "a place of the table");
        assert!(at.is_none_or(|at| self.kept[at].id == id), "the one asked for");
        at
    }
}

/// The building a garrison's goal names (`EEUGLoadGarrison+0x50`), when it is not known to be the
/// one that holds the goal.
fn garrison_named(goal: &Goal) -> Option<u32> {
    let named = match goal.target {
        Target::Board { container, garrison: true, .. } => Some(container),
        Target::Garrison { other, .. } => other,
        _ => None,
    };
    assert!(named.is_none() || goal.is_some(), "a goal names it");
    assert!(named != Some(u32::MAX), "a unit's id");
    named
}

impl World<'_> {
    /// The unit a counted reference to `id` reads: the unit itself, alive or dead, the old unit
    /// of a pair of this tick's ([`World::unit_or_replaced`]), or the body kept of one rebuilt
    /// in an earlier tick.
    pub(crate) fn body_named(&self, id: u32) -> Option<Unit> {
        let found = self.unit_or_replaced(id).or_else(|| {
            let at = self.gone_bodies.find(id)?;
            Some(self.gone_bodies.all()[at].unit())
        });
        assert!(found.is_none_or(|unit| unit.id == id), "the one asked for");
        assert!(found.is_none_or(|unit| usize::from(unit.class) < self.rules.classes.len()));
        found
    }

    /// At a tick's end, before the swaps `pairs` are forgotten: keeps the bodies of their old
    /// units that a unit's last attacker, a shot's launcher, an attack goal or a garrison's goal
    /// (a building's own, a citizen's clone, a rally) still names, and
    /// lets go those that nobody names any more. Run only in a tick that rebuilt something.
    pub(crate) fn keep_bodies(&mut self, pairs: &[(u32, u32)]) {
        assert!(!pairs.is_empty(), "called with swaps");
        let before = &*self.gone_bodies;
        let most = before.all().len() + pairs.len();
        let mut held = [false; BODIES_MAX];
        let mut fresh = [false; crate::unit_swaps::SWAPS_MAX];
        let mut name = |id: u32| {
            if let Some(at) = before.find(id) {
                held[at] = true;
            } else if let Some(at) = pairs.iter().position(|(old, _)| *old == id) {
                fresh[at] = true;
            }
        };
        for index in 0..self.unit_count {
            let unit = &self.units()[crate::map::index(index)];
            if unit.alive {
                unit.attacker.into_iter().chain(self.goal_target(unit)).for_each(&mut name);
            }
            // A ruin holds load goals as a standing building does.
            if unit.alive || unit.corpse > 0 {
                let own = [unit.goal, unit.chain.order];
                let goals = own.iter().chain(self.goals_queued(unit));
                goals.filter_map(garrison_named).for_each(&mut name);
                let rallies = unit.rally.goals().iter();
                rallies.filter(|r| matches!(r, Rally::Garrison { .. })).for_each(|rally| {
                    rally.unit().into_iter().for_each(&mut name);
                });
            }
        }
        self.shots().iter().for_each(|shot| name(shot.source.id));
        self.gone_bodies.keep(&held);
        for ((old, _), _) in pairs.iter().zip(fresh).filter(|(_, fresh)| *fresh) {
            if let Some(unit) = self.unit_or_replaced(*old).filter(|unit| !unit.alive) {
                self.gone_bodies.push(Body::of(&unit));
            }
        }
        assert!(self.gone_bodies.all().len() <= most, "no body made up");
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::{BODIES_MAX, Body, GoneBodies};
    use crate::behavior::{Target, action};
    use crate::units::Unit;
    use crate::world::World;
    use crate::world::tests::Fixture;

    /// A shooter of class 1 (player 0, on (18, 14)) whose shot is in flight at a unit of player 1
    /// on (14, 14), and a tick that rebuilds the shooter as class 2 meanwhile. The new unit then
    /// walks off to the other side of the victim. Returns the old shooter's id.
    fn shot_by_one_rebuilt(world: &mut World<'_>) -> u32 {
        // The world's first unit, whose id is 0, is another.
        world.spawn(0, 2, 16.5, 20.5, None).unwrap();
        let shooter = world.spawn(0, 1, 18.5, 14.5, None).unwrap();
        let victim = world.spawn(1, 1, 14.5, 14.5, None).unwrap();
        world.set_war(0, 1, true);
        world.set_war(1, 0, true);
        let (s, v) = (world.index_of(shooter).unwrap(), world.index_of(victim).unwrap());
        world.strike(s, v);
        assert_eq!(world.shots().len(), 1, "in flight");
        world.added.ticking = true;
        world.convert_units(0, 1, 2);
        world.add_pending_units();
        world.added.ticking = false;
        world.apply_unit_swaps();
        assert!(world.index_of(shooter).is_none(), "the old id names nobody");
        world.unit_mut(s).x = 10.5;
        world.moved(s);
        shooter
    }

    fn fixture() -> Fixture {
        let mut fixture = Fixture::sized(16);
        (fixture.classes[1].unit_class, fixture.classes[2].unit_class) = (5, 5);
        fixture.classes[1].range = 6.0;
        fixture.classes[1].projectile = 3;
        fixture.classes[3].acceleration = 2.0;
        fixture
    }

    /// A victim struck by the shell of a launcher rebuilt in flight remembers the old body, and
    /// RunFromAttacker (0062371e) runs from the tile it stood on: a player's goal, two draws,
    /// away from +x though the new unit stands on −x. A game saved in between runs the same. The
    /// port went Idle with no draw, where NeoEE's Priest ran.
    #[test]
    fn a_victim_runs_from_the_body_of_a_rebuilt_launcher() {
        let mut fixture = fixture();
        let mut world = fixture.world(7);
        let old = shot_by_one_rebuilt(&mut world);
        let source = world.shots()[0].source;
        assert_eq!(source.id, old, "the shot's launcher is the old one");
        let body = world.body_named(old).expect("the shot names it");
        assert_eq!((body.alive, body.class, body.owner, body.tile()), (false, 1, 0, (18, 14)));
        let mut bytes = std::vec![0u8; 1 << 22];
        let length = crate::save::save(&world, &mut bytes).unwrap();
        for loaded in [false, true] {
            if loaded {
                crate::save::load(&mut world, &bytes[..crate::map::index(length)]).unwrap();
            }
            world.attacked(2, old);
            assert_eq!(world.units()[2].attacker, Some(old), "remembered");
            let mut drawn = crate::random::Random::with_state(world.random_state());
            for _ in 0..2 {
                drawn.generate();
            }
            assert_eq!(world.run_from_attacker(2), action::PREPARE_TO_MOVE, "it runs");
            assert_eq!(world.random_state(), drawn.state(), "spread and side");
            let goal = world.units()[2].goal;
            assert!(goal.player, "as the player's order (00623879)");
            let Target::Location { x, .. } = goal.target else { panic!("a location goal") };
            assert!(x <= 14, "away from (18, 14): {x}");
        }
    }

    /// A body goes with the last that names it: kept through another tick's swaps while its shot
    /// flies or its victim remembers it, and let go at the first swaps after.
    #[test]
    fn a_body_nobody_names_is_let_go() {
        let mut fixture = fixture();
        let mut world = fixture.world(7);
        let old = shot_by_one_rebuilt(&mut world);
        let pairs = [(1u32 << 20, 2u32 << 20)];
        world.keep_bodies(&pairs);
        assert!(world.body_named(old).is_some(), "the shot names it");
        world.shot_count = 0;
        world.unit_mut(2).attacker = Some(old);
        world.keep_bodies(&pairs);
        assert!(world.body_named(old).is_some(), "the victim names it");
        world.unit_mut(2).attacker = None;
        world.keep_bodies(&pairs);
        assert!(world.body_named(old).is_none(), "nobody does");
    }

    /// The table holds its bound and one body an id, and a body's words read back as it; words
    /// that are no body are refused.
    #[test]
    fn bodies_are_kept_within_bounds_and_read_back() {
        let unit =
            Unit { id: 7, class: 3, owner: 2, held: true, x: 1.25, y: 9.5, ..Unit::default() };
        let body = Body::of(&Unit { alive: false, ..unit });
        assert_eq!(Body::from_words(body.words(), 4), Some(body));
        assert_eq!(Body::from_words(body.words(), 3), None, "no such class");
        let [id, whose, x, y] = body.words();
        assert_eq!(Body::from_words([id, whose | 2 << 24, x, y], 4), None, "no flag");
        assert_eq!(Body::from_words([id, whose, f32::NAN.to_bits(), y], 4), None, "no place");
        let mut bodies = GoneBodies::EMPTY;
        for id in 0..u32::try_from(BODIES_MAX).unwrap() {
            assert!(bodies.push(Body { id, ..body }));
            assert!(!bodies.push(Body { id, ..body }), "there already");
        }
        assert_eq!(bodies.all().len(), BODIES_MAX);
    }
}
