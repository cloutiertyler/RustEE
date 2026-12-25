//! F5's see-through modes (`EEUIEMGToggleShowHiddenUnits::ProcessEvent` 0064a102, bound to F5
//! alone by the main game form `EEUIFMainGame::EEUIFMainGame` 0064c8b0, vtable 0082f6d8;
//! `notes/camera_input.md` 5): `DAT_00919448` steps 0, 1, 2 and back, each step announcing its
//! line (0x21aa, 0x21ab, 0x21ac) on the chat log, and `PrepareRenderFrame_0050130d` copies it
//! to `DAT_009125c8` for the frame, where `ComputeObjectDrawOpacity_005044d7` reads it.
//!
//! The objects it can draw through are those of a class with `+0x618` set (`dbobjects` 0x3ae, which
//! the schema calls `is_tree`): the trees, and nearly every building, wall, gate, wonder and
//! scaffolding too. So the modes see through buildings as through trees, and "tree" below
//! means any of them. (`+0x619`, beside it, is the trees' alone: resource type 3, 0061d466.)
//!
//! Mode 2 draws every tree through. Mode 1 draws a tree through while a unit stands behind it:
//! a unit that hides behind trees marks those in front of it whenever it moves, each with the
//! parts chained after it (a gate's), and each marked tree looks again behind itself once a second (in a three-second cycle), keeping the
//! mark while something is there ([`ModeOne`]). The original keeps the marks in each object's
//! render flags; the port keeps them beside the scene, and sees a move as a unit's place
//! changing between frames **[port]**.

/// The opacity a see-through object is drawn at (`DAT_0082c2f0`, 0.35).
pub const OPACITY: f32 = 0.35;

/// The mode after `mode`, and the `Language.dll` line the step announces: 0 to 1 says
/// 0x21aa, 1 to 2 says 0x21ab, 2 back to 0 says 0x21ac.
pub fn next(mode: u8) -> (u8, u32) {
    assert!(mode <= 2, "one of the three modes");
    let next = match mode {
        0 => (1, 0x21aa),
        1 => (2, 0x21ab),
        _ => (0, 0x21ac),
    };
    assert_ne!(next.0, mode, "F5 always changes the mode");
    assert!((0x21aa..=0x21ac).contains(&next.1), "one of the three lines");
    next
}

/// The mode the frame is drawn in when the person chose `mode`: in a cinematic
/// (`DAT_00918ea0`) the marks of mode 1 are cleared and none is made (0061648e, 005ea87e), so
/// nothing shows through; mode 2 stays. Back in play the port marks afresh, as on entering the
/// mode, where the original waits for each unit to move **[port]**.
pub fn drawn(mode: u8, cinematic: bool) -> u8 {
    assert!(mode <= 2, "one of the three modes");
    let drawn = if cinematic && mode == 1 { 0 } else { mode };
    assert!(drawn == mode || cinematic, "as chosen in play");
    drawn
}

/// The opacity mode `mode` gives an object whose class is a tree (class `+0x618`, `dbobjects`
/// `hides_units`), before the cloaked fade and the rest (`ComputeObjectDrawOpacity_005044d7`):
/// in mode 2 every tree at [`OPACITY`]; in mode 1 an object [`ModeOne::shows_through`] answers
/// for (`through`).
pub fn opacity(mode: u8, tree: bool, through: bool) -> Option<f32> {
    assert!(mode <= 2, "one of the three modes");
    let drawn = ((mode == 2 && tree) || (mode == 1 && through)).then_some(OPACITY);
    assert!(drawn.is_none() || tree || through, "only trees, or what mode 1 shows through");
    drawn
}

/// An object's render flags (`+0x44`): it moved and should mark the trees in front of it
/// (0x10, set by `EEUnit::SetPosition` at 00617030 and for every hider as mode 1 begins), it is
/// drawn through (0x20), and the second, counted modulo 3, from which it looks again (bits 0
/// and 1).
const MOVED: u8 = 0x10;
const THROUGH: u8 = 0x20;
const PHASE: u8 = 3;

/// The unit classes of aircraft (class `+0x5d4` bit 0, `EEUnitClass::EEUnitClass` 0061c35b).
const AIRCRAFT: [i32; 5] = [3, 7, 17, 26, 28];
/// The unit classes whose class `+0x620` is set (the same constructor).
const SET_PIECES: [i32; 4] = [9, 11, 12, 20];
/// The family that hides behind trees whatever it is (class `+0x4c4` 0x2e).
const HIDING_FAMILY: i32 = 0x2e;
/// The citizens' unit classes.
const CITIZENS: [i32; 2] = [6, 0x16];
/// The unit classes listed on every tile of their footprint: ambient, resources, buildings,
/// walls, gates and fortresses (`notes/world.md` 3.3.1, `game::contacts`).
const LISTED_WHOLE: [i32; 8] = [0, 1, 2, 19, 21, 24, 25, 29];
/// A tile's number is `y` times this and `x` (`World::tile_listing`).
const TILE_STRIDE: u32 = 512;
/// The most parts a chain holds that are marked with their first (a gate's five, a runway's).
const CHAIN_MAX: u32 = 16;
/// No object on a tile's chain.
const NONE: u32 = u32::MAX;

/// The tree classes, as the scene keeps them.
pub type TreeSet = std::collections::BTreeSet<u16>;

/// What mode 1 reads of one unit in a frame.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Object {
    pub id: u32,
    /// Where it stands, and the tile it keeps (`+0x1c`, `+0x20`), its footprint's low corner;
    /// `None` off the map or held.
    pub place: (f32, f32),
    pub tile: Option<(u32, u32)>,
    /// The tiles a side, from that one, whose lists it is on.
    pub listed: u32,
    /// The id of the unit after it in its chain (`+0x1d0`).
    pub after: Option<u32>,
    /// Its class's footprint (`+0x58c`).
    pub size: u32,
    /// A tree (class `+0x618`).
    pub tree: bool,
    /// A complex unit (`+0x30` set), and one that hides behind trees (`+0x346`).
    pub complex: bool,
    pub hider: bool,
    /// Behind a tree, it keeps the tree drawn through (0061648e's test).
    pub keeps: bool,
    /// A foundation not yet begun (slot 22, `+0x345`).
    pub foundation: bool,
    /// Cloaked and hidden (`+0x339` and `+0x33a`) from the person: another player's whose
    /// stance toward the person is not peace (`owner+0x9e4[person]`). Such a unit takes
    /// `EEComplexUnit::virtual_16`'s second path (005eaade), looking behind itself as a tree
    /// does, and marks no tree; one behind a tree (a simple one) keeps nothing.
    pub shrouded: bool,
}

/// Whether units of `class` hide behind trees (`+0x346`, `EEComplexUnit::Initialize_005ed24b`):
/// moving units that are not aircraft, trees or set pieces, and family 0x2e.
fn hides(class: &game::classes::Class, tree: bool) -> bool {
    let ground = !AIRCRAFT.contains(&class.unit_class) && !SET_PIECES.contains(&class.unit_class);
    let hides = (ground && !tree && class.maximum_velocity > 0.0) || class.family == HIDING_FAMILY;
    assert!(class.family == HIDING_FAMILY || !hides || !tree, "a tree hides nothing");
    hides
}

impl Object {
    /// `unit` of `world` as mode 1 reads it.
    pub fn of(
        world: &game::world::World<'_>,
        unit: &game::units::Unit,
        (trees, viewer): (&TreeSet, u8),
    ) -> Object {
        let tree = trees.contains(&unit.class);
        let Some(class) = world.class(unit.class) else {
            return Object { id: unit.id, place: (unit.x, unit.y), tree, ..Object::default() };
        };
        let complex = game::units::is_complex(class, unit.class);
        let hider = complex && hides(class, tree);
        // Behind a tree: a moving simple object that is no tree and no set piece, or a hider
        // with hit points or, the world's and no citizen, an amount left.
        let moving =
            !tree && !SET_PIECES.contains(&class.unit_class) && class.maximum_velocity > 0.0;
        let remains = unit.amount > 0 && !CITIZENS.contains(&class.unit_class) && unit.owner == 0;
        let shrouded =
            unit.cloaked && unit.hidden && unit.owner != viewer && world.at_war(unit.owner, viewer);
        let keeps =
            if complex { hider && (unit.hit_points > 0 || remains) } else { moving && !shrouded };
        let placed = (unit.alive || unit.corpse > 0 || world.felled(unit)) && !unit.held;
        let object = Object {
            id: unit.id,
            place: (unit.x, unit.y),
            tile: world
                .tile_listing(unit)
                .filter(|_| placed)
                .map(|(tile, _)| (tile % TILE_STRIDE, tile / TILE_STRIDE)),
            listed: if LISTED_WHOLE.contains(&class.unit_class) {
                class.tile_size.max(1)
            } else {
                1
            },
            after: game::chains::linked_id(unit.next),
            size: class.tile_size,
            tree,
            complex,
            hider,
            keeps,
            foundation: unit.foundation,
            shrouded,
        };
        assert!(!object.hider || object.complex, "only a complex unit hides");
        assert!(!object.keeps || !object.tree || object.hider, "a tree keeps nothing");
        object
    }
}

/// Mode 1's state across frames (`ComputeObjectDrawOpacity_005044d7` with `DAT_009125c8` 1):
/// each unit's render flags and where it was last seen, and the frame's objects chained by
/// tile (the original's tile object chains, `FUN_004039ac`).
#[derive(Debug, Default)]
pub struct ModeOne {
    flags: Vec<u8>,
    objects: Vec<Object>,
    heads: Vec<u32>,
    /// A tile's list: an object's index and the next entry, [`NONE`] at the end.
    entries: Vec<(u32, u32)>,
    /// The objects that stand in a chain, by id (a gate's parts).
    chained: std::collections::BTreeMap<u32, u32>,
    side: u32,
    mode: u8,
}

impl ModeOne {
    /// The frame's step before drawing in `mode`: [`ModeOne::step`] over the world's units.
    pub fn frame(
        &mut self,
        world: &game::world::World<'_>,
        (mode, viewer): (u8, u8),
        trees: &TreeSet,
    ) {
        let objects = world.units().iter().map(|u| Object::of(world, u, (trees, viewer)));
        self.step(objects, mode, world.map().side());
        assert_eq!(self.objects.len(), world.units().len(), "an object per unit");
        assert_eq!(self.mode, mode, "the mode kept");
    }

    /// The frame's objects: an entry for a new unit starts clear, a unit seen elsewhere than
    /// last frame is flagged as moved, and on entering mode 1 every hider is (`FUN_0064a102`);
    /// in mode 1 the objects on the map, `side` tiles a side, are listed on their tiles, in
    /// table order.
    pub fn step(&mut self, objects: impl Iterator<Item = Object>, mode: u8, side: u32) {
        let entering = mode == 1 && self.mode != 1;
        let mut count = 0;
        for (at, object) in objects.enumerate() {
            if at == self.objects.len() {
                self.objects.push(object);
                self.flags.push(0);
            } else if self.objects[at].id != object.id {
                self.flags[at] = 0;
            } else if self.objects[at].place != object.place {
                self.flags[at] |= MOVED;
            }
            if entering && object.hider {
                self.flags[at] |= MOVED;
            }
            self.objects[at] = object;
            count = at + 1;
        }
        self.objects.truncate(count);
        self.flags.truncate(count);
        self.mode = mode;
        if mode == 1 {
            self.side = side;
            self.heads.clear();
            self.heads.resize((side * side) as usize, NONE);
            self.entries.clear();
            self.chained.clear();
            for at in (0..count).rev() {
                let object = self.objects[at];
                let index = u32::try_from(at).expect("a unit index");
                if object.complex && object.tree {
                    self.chained.insert(object.id, index);
                }
                let Some((x, y)) = object.tile else { continue };
                for (i, j) in (0..object.listed * object.listed)
                    .map(|n| (x + n % object.listed, y + n / object.listed))
                    .filter(|t| t.0 < side && t.1 < side)
                {
                    let entry = u32::try_from(self.entries.len()).expect("a bounded table");
                    let head = &mut self.heads[(j * side + i) as usize];
                    self.entries.push((index, *head));
                    *head = entry;
                }
            }
        }
        assert_eq!(self.flags.len(), self.objects.len(), "a flag per object");
        assert!(side <= 65_536, "a map side");
    }

    /// The objects listed on tile `(x, y)`, none off the map.
    fn listed_on(&self, (x, y): (i64, i64)) -> impl Iterator<Item = usize> + '_ {
        let side = i64::from(self.side);
        let on_map = (0..side).contains(&x) && (0..side).contains(&y);
        let mut at =
            if on_map { self.heads[usize::try_from(y * side + x).expect("on it")] } else { NONE };
        assert!(at == NONE || (at as usize) < self.entries.len(), "an entry");
        (0..self.entries.len()).map_while(move |_| {
            let (object, next) = *self.entries.get(at as usize)?;
            at = next;
            Some(object as usize)
        })
    }

    /// Whether object `at` shows through in mode 1, at game clock `clock` (`EEPhysics+0xd0`):
    /// a tree, or an object flagged as moved, asks its class's slot 16; any other is drawn
    /// whole. A hider (`EEComplexUnit::virtual_16` 005ea87e) marks the trees in front of it
    /// once it has moved; a tree, or a complex unit that hides nothing, looks again behind
    /// itself ([`ModeOne::look_again`]). The answer is the through flag, unless the object is a
    /// foundation not yet begun (slot 22). A hider cloaked and hidden from the person
    /// ([`Object::shrouded`]) takes the tree's path and marks nothing (005ea87e's test).
    pub fn shows_through(&mut self, at: usize, clock: u32) -> bool {
        let object = self.objects[at];
        if !object.tree && self.flags[at] & MOVED == 0 {
            return false;
        }
        if object.hider && !object.shrouded {
            if self.flags[at] & MOVED != 0 && object.tile.is_some() {
                self.mark_trees(at, clock);
            }
        } else {
            self.look_again(at, clock);
        }
        let through = self.flags[at] & THROUGH != 0 && !(object.complex && object.foundation);
        assert!(self.flags[at] & PHASE < 3, "a second modulo 3");
        assert!(!through || self.flags[at] & THROUGH != 0, "through only when flagged");
        through
    }

    /// A hider's marks (005ea87e): every tree other than itself on its tile and the three in
    /// front, `(x, y − 1)`, `(x + 1, y − 1)` and `(x + 1, y)`, is drawn through from the next
    /// second on, with every part chained after it; its moved flag is cleared.
    fn mark_trees(&mut self, at: usize, clock: u32) {
        let (x, y) = self.objects[at].tile.expect("on the map");
        let (x, y) = (i64::from(x), i64::from(y));
        let phase = second(clock.wrapping_add(2));
        for tile in [(x, y), (x, y - 1), (x + 1, y - 1), (x + 1, y)] {
            let front: Vec<usize> =
                self.listed_on(tile).filter(|o| *o != at && self.objects[*o].tree).collect();
            for first in front {
                let mut part = Some(first);
                for _ in 0..CHAIN_MAX {
                    let Some(o) = part else { break };
                    self.flags[o] = (self.flags[o] | THROUGH) & !PHASE | phase;
                    let after = self.objects[o].after;
                    part = after.and_then(|id| self.chained.get(&id)).map(|o| *o as usize);
                }
            }
        }
        self.flags[at] &= !MOVED;
        assert!(phase < 3, "a second modulo 3");
        assert_eq!(self.flags[at] & MOVED, 0, "marked");
    }

    /// An object looking behind itself (`EEUnit::virtual_16` 0061648e, and 005ea87e's other
    /// path): when drawn through and its second has come, it is cleared and looks at the tiles
    /// behind it, the last listed first: `(x, y)`, `(x, y + 1)`, `(x − 1, y + 1)` and
    /// `(x − 1, y)` for a footprint under 2, else `(x, y)`, the column `x − 1` from `y + size`
    /// down and the row `y + size` from `x − 1 + size` down. Any object there that keeps it
    /// ([`Object::keeps`]) keeps it drawn through from the next second.
    fn look_again(&mut self, at: usize, clock: u32) {
        let flags = self.flags[at];
        let Some((x, y)) = self.objects[at].tile else { return };
        if flags & THROUGH == 0 || flags & PHASE > second(clock) {
            return;
        }
        self.flags[at] = flags & !(THROUGH | PHASE);
        let (x, y, size) = (i64::from(x), i64::from(y), i64::from(self.objects[at].size));
        let small = [(x, y), (x, y + 1), (x - 1, y + 1), (x - 1, y)];
        let column = (y..=y + size).rev().map(|j| (x - 1, j));
        let row = (x..x + size).rev().map(|i| (i, y + size));
        let large = core::iter::once((x, y)).chain(column).chain(row);
        let kept = if size < 2 {
            small.iter().rev().any(|&t| self.keeps_on(t))
        } else {
            large.collect::<Vec<_>>().iter().rev().any(|&t| self.keeps_on(t))
        };
        if kept {
            self.flags[at] |= THROUGH | second(clock.wrapping_add(2));
        }
        assert!(size >= 0, "a footprint");
        assert_eq!(self.flags[at] & MOVED, flags & MOVED, "the moved flag kept");
    }
}

impl ModeOne {
    /// Whether an object on `tile` keeps a tree drawn through ([`Object::keeps`]).
    fn keeps_on(&self, tile: (i64, i64)) -> bool {
        let keeps = self.listed_on(tile).any(|o| self.objects[o].keeps);
        assert!(!keeps || !self.objects.is_empty(), "something stands there");
        keeps
    }
}

/// The second, modulo 3, of game clock `clock`.
fn second(clock: u32) -> u8 {
    let second = u8::try_from(clock / 1000 % 3).expect("under 3");
    assert!(second < 3, "modulo 3");
    second
}

#[cfg(test)]
mod tests {
    use super::{ModeOne, OPACITY, Object, drawn, next, opacity};
    use crate::hotkeys::{Hotkey, Modifiers, find};

    /// F5 walks the three modes with their lines, and only the second shows the trees through.
    #[test]
    fn f5_walks_the_modes_and_the_second_sees_through_trees() {
        assert_eq!(next(0), (1, 0x21aa));
        assert_eq!(next(1), (2, 0x21ab));
        assert_eq!(next(2), (0, 0x21ac));
        assert_eq!(opacity(2, true, false), Some(OPACITY));
        assert_eq!(opacity(1, false, true), Some(OPACITY), "what mode 1 shows through");
        let none = (opacity(2, false, false), opacity(0, true, true), opacity(1, true, false));
        assert_eq!(none, (None, None, None));
        assert_eq!(find(0x3f, Modifiers::default()), Some(Hotkey::SeeThrough), "F5 alone");
        let shift = Modifiers { shift: true, ..Modifiers::default() };
        assert_eq!(find(0x3f, shift), None, "not with Shift");
    }

    /// A tree at (5, 5) and a hider at `(x, y)`, on a map of 16.
    fn scene(hider: (u32, u32)) -> [Object; 2] {
        let tree = Object {
            id: 1,
            place: (5.5, 5.5),
            tile: Some((5, 5)),
            size: 1,
            listed: 1,
            tree: true,
            ..Object::default()
        };
        let place = (hider.0 as f32 + 0.5, hider.1 as f32 + 0.5);
        let unit = Object {
            id: 2,
            place,
            tile: Some(hider),
            size: 1,
            listed: 1,
            complex: true,
            hider: true,
            keeps: true,
            ..Object::default()
        };
        [tree, unit]
    }

    /// Mode 1 (005ea87e, 0061648e): entering it flags the hider, which marks the tree in front
    /// of it, `(x, y − 1)`; the tree then looks behind itself, finds the hider and is drawn
    /// through, the hider whole. Once the hider has walked off, the tree looks again when its
    /// second comes round and is drawn whole; before then (its second 2, the clock's 1) it
    /// keeps the mark.
    #[test]
    fn mode_one_shows_a_tree_through_while_a_unit_is_behind_it() {
        let mut mode = ModeOne::default();
        mode.step(scene((5, 6)).into_iter(), 1, 16);
        assert!(!mode.shows_through(1, 0), "the hider is drawn whole");
        assert!(mode.shows_through(0, 0), "the tree in front of it shows through");
        mode.step(scene((9, 9)).into_iter(), 1, 16);
        assert!(!mode.shows_through(1, 0), "moved: it marks nothing near (9, 9)");
        assert!(!mode.shows_through(0, 0), "nothing behind the tree now");
        // Marked at 1998 ms: the second of 2000 is 2, so the tree waits until the clock's is.
        mode.step(scene((5, 6)).into_iter(), 1, 16);
        assert!(!mode.shows_through(1, 1998), "the hider moved back and marks the tree");
        mode.step(scene((12, 12)).into_iter(), 1, 16);
        assert!(!mode.shows_through(1, 1998), "and walks off again");
        assert!(mode.shows_through(0, 1999), "second 1: not looked at again");
        assert!(!mode.shows_through(0, 2000), "second 2: nothing behind");
    }

    /// Outside mode 1 nothing is flagged on entering, so a unit that is neither a tree nor
    /// moved never asks; in mode 1 a tree never marked, and a moved unit that hides nothing
    /// and was never marked, are drawn whole.
    #[test]
    fn mode_one_asks_only_trees_and_moved_units() {
        let mut mode = ModeOne::default();
        mode.step(scene((5, 6)).into_iter(), 0, 16);
        mode.step(scene((5, 6)).into_iter(), 0, 16);
        assert!(!mode.shows_through(1, 0), "not moved, not entering");
        let [tree, mut site] = scene((4, 5));
        (site.hider, site.foundation, site.keeps) = (false, true, true);
        mode.step([tree, site].into_iter(), 1, 16);
        assert!(!mode.shows_through(0, 0), "a tree never marked stays whole");
        assert!(!mode.shows_through(1, 0), "moved, it hides nothing and was never marked");
    }

    /// A building of three tiles a side shows through for a unit behind any of its far tiles,
    /// not for one in front, and a gate's parts after the marked one are marked with it:
    /// building and gate are "trees" to the original (class `+0x618`), listed on their whole
    /// footprint.
    #[test]
    fn mode_one_shows_buildings_through_and_a_gate_whole() {
        let building = |id: u32, tile: (u32, u32), size: u32, after: Option<u32>| Object {
            id,
            tile: Some(tile),
            size,
            listed: size,
            after,
            tree: true,
            complex: true,
            ..Object::default()
        };
        let shown = |hider: (u32, u32)| {
            let mut mode = ModeOne::default();
            let site = building(1, (4, 4), 3, None);
            mode.step([site, scene(hider)[1]].into_iter(), 1, 16);
            assert!(!mode.shows_through(1, 0), "the unit is drawn whole");
            mode.shows_through(0, 0)
        };
        for behind in [(3, 4), (3, 6), (3, 7), (4, 7), (6, 7)] {
            assert!(shown(behind), "behind it at {behind:?}");
        }
        for before in [(4, 3), (7, 4), (7, 7), (2, 5), (5, 8)] {
            assert!(!shown(before), "not behind it at {before:?}");
        }
        let mut mode = ModeOne::default();
        let gate = [building(7, (5, 5), 1, Some(8)), building(8, (9, 5), 1, None)];
        mode.step(gate.into_iter().chain([scene((5, 6))[1]]), 1, 16);
        assert!(!mode.shows_through(2, 1998), "the unit marks what is in front of it");
        assert!(mode.shows_through(0, 1999), "the part it stands behind");
        assert!(mode.shows_through(1, 1999), "and the part after it");
        assert_eq!((drawn(1, true), drawn(2, true), drawn(1, false)), (0, 2, 1));
    }

    /// A xorshift64* generator: one seed, one sequence.
    struct Rng(u64);

    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 >> 12;
            self.0 ^= self.0 << 25;
            self.0 ^= self.0 >> 27;
            self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
        }
        fn below(&mut self, limit: u64) -> u64 {
            (self.next() >> 20) % limit
        }
    }

    /// Frames of random objects (new, moved, gone, held off the map, on tiles past the side,
    /// of any footprint) through any sequence of modes, every object asked at every clock,
    /// never panic, and the answers stay whole in mode 0 and 2's bookkeeping.
    #[test]
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_possible_wrap,
        clippy::cast_precision_loss,
        clippy::cast_sign_loss,
        reason = "a test generator's numbers"
    )]
    fn random_frames_never_panic() {
        let mut rng = Rng(0x5ee7_0001);
        let mut mode_one = ModeOne::default();
        let mut count = 12u64;
        for frame in 0..400u32 {
            let side = 1 + rng.below(20) as u32;
            count = (count + rng.below(5)).saturating_sub(rng.below(5)).clamp(0, 40);
            let objects: Vec<Object> = (0..count)
                .map(|n| {
                    let tile = (rng.below(5) != 0).then(|| {
                        (
                            rng.below(u64::from(side) + 3) as u32,
                            rng.below(u64::from(side) + 3) as u32,
                        )
                    });
                    let hider = rng.below(3) == 0;
                    Object {
                        id: if rng.below(10) == 0 { rng.below(50) as u32 } else { n as u32 },
                        place: (rng.below(30) as f32, rng.below(30) as f32),
                        tile,
                        size: rng.below(6) as u32,
                        listed: 1 + rng.below(5) as u32,
                        after: Some(rng.below(50) as u32).filter(|id| *id != 0),
                        tree: !hider && rng.below(2) == 0,
                        complex: hider || rng.below(2) == 0,
                        hider,
                        keeps: rng.below(2) == 0,
                        foundation: rng.below(4) == 0,
                        shrouded: rng.below(4) == 0,
                    }
                })
                .collect();
            let mode = rng.below(3) as u8;
            let len = objects.len();
            mode_one.step(objects.into_iter(), mode, side);
            if mode == 1 {
                let clock = frame * 137 + rng.below(3000) as u32;
                for at in 0..len {
                    let _ = mode_one.shows_through(at, clock);
                }
            }
            assert_eq!(opacity(mode, true, false).is_some(), mode == 2);
        }
        let _ = (next(0), mode_one);
    }

    /// A footprint of 0, of 1 and a large one all look behind themselves without leaving the
    /// table, including at the map's corners, where the tiles behind are off the map.
    #[test]
    fn corners_and_footprints() {
        for size in [0u32, 1, 2, 5, 40] {
            for corner in [(0u32, 0u32), (15, 0), (0, 15), (15, 15)] {
                let tree = Object {
                    id: 1,
                    place: (0.5, 0.5),
                    tile: Some(corner),
                    size,
                    tree: true,
                    ..Object::default()
                };
                let mut mode = ModeOne::default();
                mode.step([tree].into_iter(), 1, 16);
                for clock in [0, 999, 1000, 2000, u32::MAX] {
                    assert!(!mode.shows_through(0, clock), "alone, nothing keeps it through");
                }
            }
        }
    }

    /// A hider cloaked and hidden from the person (`EEComplexUnit::virtual_16` 005ea87e's first
    /// test) takes the tree's path: entering mode 1 flags it as moved, but it marks no tree
    /// in front of it, where the same unit in plain view marks one.
    #[test]
    fn a_shrouded_hider_marks_no_tree() {
        let run = |shrouded: bool| {
            let mut mode = ModeOne::default();
            let [tree, mut unit] = scene((5, 6));
            unit.shrouded = shrouded;
            mode.step([tree, unit].into_iter(), 1, 16);
            assert!(!mode.shows_through(1, 0), "the hider itself is drawn whole");
            mode.shows_through(0, 0)
        };
        assert!(run(false), "seen, it marks the tree in front of it");
        assert!(!run(true), "shrouded, it marks nothing");
    }
}
