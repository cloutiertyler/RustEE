//! Chained units (`notes/actions.md` 7.1): a gate is five units of its class, linked through
//! two words of each, `+0x1cc` (the unit before it, [`Unit::container`]) and `+0x1d0` (the unit
//! after it, [`Unit::next`]). `EEComplexUnit::SetContainer_005f0533` writes both together, so
//! the links are a doubly linked list whose head has no container.
//!
//! A gate is built over five standing wall pieces in a line (`FUN_006022e3`, from
//! `EEMBuildGate::Execute` 004b3c04 and the editor's `EESEAPlaceGate::Execute` 00598e97): each
//! piece is rebuilt as a part of the gate's class (`ReplaceUnitWithClass_0062f192`), in tile
//! order, so the parts' ids follow one another. Part 2, the middle tile, heads the chain; then
//! come the doors either side of it, 1 and 3, then the posts at the ends, 0 and 4
//! (`EEUCGate::GetPart` 00602af1 walks it back from the last). The posts stand idle; the three
//! doors start Closed, and only the head opens and closes, copying how far it stands open to
//! the posts (`EEUCGate::UpdateUnit` 00603790).
//!
//! What the links do: damage to any part goes to the head (`EEUnit::TakeDamage` 006172bc), and
//! when a unit of the chain dies those after it die with it (`EEComplexUnit::Kill` 005ed43f,
//! [`World::kill_as`]), each a body of its own, though only a head has turns; one that enters
//! ResourcesRotting, UnitRotting or Dead takes those after it along (`EEUnitClass::EnterAction`
//! 0061ad41, 6001 to 6003, `crate::death`). An attacker or a repairer sent to an
//! open door is sent to a post instead (`PickGateChainPart_006311a8`).
//!
//! The new parts have no id until the tick's end, when their owner adds them and asks for their
//! activation (`crate::active`), which only a unit with no container gets: so the head joins
//! the active list at the back a tick after the command, and the doors and posts never do; the
//! doors take each action the head enters (`World::gate_entered`). The swap the original queues for each piece and its part (`EEPhysics::QueueUnitSwap` 0054770c,
//! applied at the tick's end by `ApplyUnitReplacements_00547025`) repoints selections, control
//! groups, air traffic, the camera, contagion, the scenario's ids and effects; it never touches
//! the active deque, which only `FlushPendingUnitQueues_0053066a` and the start's rebuild
//! (`FUN_00530989`) write.

use crate::scalar::X87;
use crate::units::Unit;
use crate::world::World;

/// The parts of a gate (`FUN_006022e3` builds five).
pub const GATE_PARTS: usize = 5;
/// The longest chain a walk follows: a gate's five parts, an airport's four pieces.
pub(crate) const CHAIN_MAX: u32 = 8;
/// The unit set of wall pieces (`dbunitset` 9, the classes with `class+0x612`).
pub(crate) const WALL_SET: i32 = 9;
/// The Trojan Horse's object, which a closed gate lets through whoever owns it
/// (`EEComplexUnit::RefusesPassage_005ec317`, `0xd1`).
const TROJAN_HORSE: u16 = 209;
/// The gate's height spread its tiles may span: at most 0.6 (`DAT_00831680`, `FUN_006036c7`).
const SPREAD_MAX: f32 = 0.6;
/// The lowest and highest heights `FUN_006036c7` starts from.
const GROUND_START: (f32, f32) = (100.0, -100.0);

/// The yaw each post is turned to, by the gate's orientation 1 to 4 (`FUN_006029ef`): part 0's
/// and part 4's.
const POST_YAWS: [[f32; 2]; 4] = [
    [-core::f32::consts::FRAC_PI_2, core::f32::consts::FRAC_PI_2],
    [0.0, core::f32::consts::PI],
    [core::f32::consts::FRAC_PI_4, -2.356_194_5],
    [-core::f32::consts::FRAC_PI_4, 2.356_194_5],
];

/// A wall piece the person's gate placement marked, with the orientation a gate over it takes
/// (`+0x33d` and `+0x270`, [`World::mark_gate_pieces`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GateMark {
    pub id: u32,
    pub orientation: u8,
}

/// Where the gate placement's ghost stands for a gate centred on `tile` in `orientation`
/// (`CreateGatePlacementGhosts_005f47f4`, from the placer's mouse handler 0063fbf4 when the
/// tile has a marked piece): three ghosts of the gate's class, on parts 0, 2 and 4's tile
/// centres, the posts turned as the built gate's are (`POST_YAWS`, through `FUN_006029ef`) and the
/// middle at yaw 0: each of its three callers passes it 0 and `FUN_006029ef` turns no door, so
/// `FUN_005f5224` leaves it there. Each is a centre and a yaw; `None` off the map's low edges or
/// for an orientation not of the four.
pub fn gate_ghost((x, y): (u16, u16), orientation: u8) -> Option<[((f32, f32), f32); 3]> {
    let tiles = gate_tiles((i32::from(x), i32::from(y)), orientation)?;
    if tiles.iter().any(|&(tx, ty)| tx < 0 || ty < 0) {
        return None;
    }
    let yaws = POST_YAWS[usize::from(orientation - 1)];
    #[allow(clippy::cast_precision_loss, reason = "tiles far below 2^24")]
    let centre = |part: usize| (tiles[part].0 as f32 + 0.5, tiles[part].1 as f32 + 0.5);
    let ghost = [(centre(0), yaws[0]), (centre(2), 0.0), (centre(4), yaws[1])];
    assert!(ghost.iter().all(|((gx, gy), _)| *gx > 0.0 && *gy > 0.0), "on the map's side");
    assert_eq!(tiles[2], (i32::from(x), i32::from(y)), "centred on the tile");
    Some(ghost)
}

/// The animation (a place among those a class keeps) a gate's part shows in `orientation`
/// (`FUN_006029ef`): the graphic's 9 for a straight gate's posts, 10 for a diagonal one's, 11 for
/// the doors.
pub fn gate_look(post: bool, orientation: u8) -> u8 {
    assert!((1..=4).contains(&orientation), "an orientation of the four");
    let graphic = match (post, orientation <= 2) {
        (true, true) => 9,
        (true, false) => 10,
        (false, _) => 11,
    };
    let place = crate::animation::GRAPHIC_INDEX.iter().position(|g| *g == graphic);
    u8::try_from(place.expect("a kept animation")).expect("a few places")
}

/// Why a gate cannot be built.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GateError {
    /// The orientation is not 1 to 4.
    Orientation,
    /// A tile of the line is off the map.
    OffMap,
    /// Fewer than five wall pieces stand on the line (the original would read past its list).
    Walls,
    /// The class is not a gate, or the player is not in the game.
    Class,
}

/// The five tiles of a gate centred on `tile` (`EEGetWallGateTiles` 00602b38), part 0 first:
/// along x for orientation 1, along y for 2, and the two diagonals for 3 and 4.
pub fn gate_tiles((x, y): (i32, i32), orientation: u8) -> Option<[(i32, i32); GATE_PARTS]> {
    let step = match orientation {
        1 => (1, 0),
        2 => (0, 1),
        3 => (-1, 1),
        4 => (1, 1),
        _ => return None,
    };
    let tiles = core::array::from_fn(|part| {
        let offset = i32::try_from(part).expect("five parts") - 2;
        (x + step.0 * offset, y + step.1 * offset)
    });
    assert_eq!(tiles[2], (x, y), "the middle part on the tile given");
    assert!((1..=4).contains(&orientation));
    Some(tiles)
}

/// The link that names the world's first unit, whose id is 0, the word a link holds for none.
/// The original's links are pointers, and gaia's first unit is chained like any other
/// (`SetContainer_005f0533`); its files write -1 for none and look 0 up (005e6024).
pub const FIRST_UNIT: u32 = u32::MAX;

/// The link to unit `id` ([`Unit::container`], [`Unit::next`]).
pub fn link_to(id: u32) -> u32 {
    assert_ne!(id, FIRST_UNIT, "no unit has this id");
    let link = if id == 0 { FIRST_UNIT } else { id };
    assert_ne!(link, 0, "0 links to none");
    link
}

/// The id of the unit `link` names, `None` for 0.
pub fn linked_id(link: u32) -> Option<u32> {
    let id = match link {
        0 => None,
        FIRST_UNIT => Some(0),
        id => Some(id),
    };
    assert_eq!(id.is_none(), link == 0, "only 0 names none");
    assert!(id.is_none_or(|id| link_to(id) == link), "the same unit both ways");
    id
}

impl World<'_> {
    /// The slot of the unit `link` names, when it is one of the world's.
    fn linked(&self, link: u32) -> Option<u32> {
        let id = linked_id(link)?;
        let found = self.index_of(id);
        assert!(found.is_none_or(|i| self.units[crate::map::index(i)].id == id));
        assert!(link != 0, "a link names a unit");
        found
    }

    /// The unit before unit `index` in its chain (`+0x1cc`).
    pub(crate) fn chain_container(&self, index: u32) -> Option<u32> {
        assert!(crate::map::index(index) < self.units.len(), "a unit slot");
        self.linked(self.units[crate::map::index(index)].container)
    }

    /// The unit after unit `index` in its chain (`+0x1d0`).
    pub(crate) fn chain_next(&self, index: u32) -> Option<u32> {
        assert!(crate::map::index(index) < self.units.len(), "a unit slot");
        self.linked(self.units[crate::map::index(index)].next)
    }

    /// The head of unit `index`'s chain, following `+0x1cc` to a unit with none (`FUN_006029a9`
    /// and the loops of `TakeDamage`, `TargetIsOpenGate_0060b175` and the passage test).
    pub(crate) fn chain_head(&self, index: u32) -> u32 {
        let mut at = index;
        for _ in 0..CHAIN_MAX {
            let Some(up) = self.chain_container(at) else { break };
            at = up;
        }
        assert!(at < self.unit_count, "a unit of the table");
        assert!(at == index || self.units[crate::map::index(index)].container != 0);
        at
    }

    /// The last unit of unit `index`'s chain, following `+0x1d0` (`FUN_0060310e`).
    pub(crate) fn chain_last(&self, index: u32) -> u32 {
        let mut at = index;
        for _ in 0..CHAIN_MAX {
            let Some(down) = self.chain_next(at) else { break };
            at = down;
        }
        assert!(at < self.unit_count, "a unit of the table");
        assert!(at == index || self.units[crate::map::index(index)].next != 0);
        at
    }

    /// Makes unit `index` follow `container` in a chain (`EEComplexUnit::SetContainer_005f0533`):
    /// its old container lets go of it, and the new one names it next. A chain made between
    /// ticks is linked after its units asked to join the active list, where the original adds
    /// them, and asks, once they are linked: so the one linked is taken off again.
    pub(crate) fn set_container(&mut self, index: u32, container: Option<u32>) {
        if let Some(old) = self.chain_container(index) {
            self.units[crate::map::index(old)].next = 0;
        }
        let link = link_to(self.units[crate::map::index(index)].id);
        let up = container.map_or(0, |c| link_to(self.units[crate::map::index(c)].id));
        self.units[crate::map::index(index)].container = up;
        if let Some(container) = container {
            self.units[crate::map::index(container)].next = link;
            self.take_off_active(index);
        }
        assert!(up != link, "no unit contains itself");
        assert!(container.is_none_or(|c| self.units[crate::map::index(c)].next == link));
    }

    /// Unit `index`, deleted, lets go of the units before and after it in its chain
    /// (`EEComplexUnit::Invalidate` 005e91c3 clears its `+0x1cc` and `+0x1d0`), while the one
    /// before it goes on naming it. So of an airport's pieces deleted from the second on, the
    /// chain ends at the second.
    pub(crate) fn deleted_unlinks(&mut self, index: u32) {
        assert!(index < self.unit_count, "a unit of the table");
        let unit = &mut self.units[crate::map::index(index)];
        assert!(unit.deleted, "only a deleted unit");
        (unit.container, unit.next) = (0, 0);
    }

    /// Part `part` of the gate unit `index` belongs to (`EEUCGate::GetPart` 00602af1), counted
    /// back from the chain's last unit: 4 the last, 0 the one before it, then 3 and 1; 2 is
    /// `index` itself.
    pub fn gate_part(&self, index: u32, part: u8) -> Option<u32> {
        let last = self.chain_last(index);
        let zero = self.chain_container(last);
        let three = zero.and_then(|z| self.chain_container(z));
        let found = match part {
            0 => zero,
            1 => three.and_then(|t| self.chain_container(t)),
            2 => Some(index),
            3 => three,
            4 => Some(last),
            _ => None,
        };
        assert!(part <= 4 || found.is_none(), "five parts");
        assert!(found.is_none_or(|f| f < self.unit_count));
        found
    }

    /// Whether unit `index` is a gate's post (`EEUCGate::IsSidePart` 00414bea): the last of
    /// its chain, or the one before the last (`EEUCGate::IsMiddlePart` 00414c14).
    pub(crate) fn gate_post(&self, index: u32) -> bool {
        let unit = self.units[crate::map::index(index)];
        let last = unit.next == 0 && unit.container != 0;
        let before_last = unit.container != 0
            && self.chain_next(index).is_some_and(|n| self.units[crate::map::index(n)].next == 0);
        assert!(!(last && before_last), "one place in the chain");
        assert!(!last || unit.container != 0, "the last part follows another");
        last || before_last
    }

    /// How far `unit`'s door stands open, 0 to 1, for drawing: a living gate's last part or the
    /// one before it (`FillRenderRecord_00502622`'s `+0x147` and `+0x108`, from the unit's
    /// `+0x228`); 0 for anything else. Presentation only: nothing in the simulation reads it.
    pub fn door_open(&self, unit: &Unit) -> f32 {
        let gate = self.class_of(unit).unit_class == crate::behavior::gates::GATE_CLASS;
        if !gate || unit.gate_open <= 0.0 || !unit.alive || unit.hit_points == 0 {
            return 0.0;
        }
        let Some(index) = self.index_of(unit.id).filter(|i| self.gate_post(*i)) else { return 0.0 };
        let open = unit.gate_open;
        assert!(index < self.unit_count, "a unit of the table");
        assert!((0.0..=1.0).contains(&open), "a share of the way");
        open
    }

    /// The gate class's slot 22 (`00602d37`): a door of a gate whose head is not Closed. The
    /// base class answers false (`004b129f`).
    pub(crate) fn open_door(&self, index: u32) -> bool {
        assert!(crate::map::index(index) < self.units.len(), "a unit slot");
        let unit = self.units[crate::map::index(index)];
        if self.class_of(&unit).unit_class != crate::behavior::gates::GATE_CLASS
            || self.gate_post(index)
        {
            return false;
        }
        let head = self.units[crate::map::index(self.chain_head(index))];
        let open = head.action != crate::behavior::gate::CLOSED;
        assert!(head.container == 0 || !self.units.is_empty(), "a head has no container");
        open
    }

    /// The part of the gate `gate` belongs to that a unit at unit `from` is sent to
    /// (`PickGateChainPart_006311a8`): from the head down the chain, the parts that are not open
    /// doors. The head counts only when nothing after it does; after it the first part found is
    /// taken whatever its distance, then any nearer (the squared distance on the stack against
    /// the kept one stored, `FUN_00406d5e`).
    pub(crate) fn pick_gate_part(&self, from: u32, gate: u32) -> Option<u32> {
        assert!(from < self.unit_count, "a unit of the table");
        let source = self.units[crate::map::index(from)];
        self.pick_gate_part_from((source.x, source.y), gate)
    }

    /// [`World::pick_gate_part`] for a unit at `from`: a projectile, which is no unit here, is
    /// one too.
    pub(crate) fn pick_gate_part_from(&self, from: (f32, f32), gate: u32) -> Option<u32> {
        use crate::scalar::X87;
        let squared = |at: u32| {
            let unit = self.units[crate::map::index(at)];
            let (dx, dy) = (X87::load(from.0) - unit.x, X87::load(from.1) - unit.y);
            dx * dx + dy * dy
        };
        let mut at = self.chain_head(gate);
        let (mut picked, mut kept, mut found) = (None, 0.0f32, false);
        if !self.open_door(at) {
            (picked, kept) = (Some(at), squared(at).store());
        }
        for _ in 0..CHAIN_MAX {
            let Some(down) = self.chain_next(at) else { break };
            at = down;
            if !self.open_door(at) && (!found || squared(at) < X87::load(kept)) {
                (picked, kept, found) = (Some(at), squared(at).store(), true);
            }
        }
        assert!(picked.is_none_or(|p| !self.open_door(p)), "never an open door");
        assert!(kept >= 0.0, "a square");
        picked
    }

    /// Whether `part` is the head `head` of a chain or one after it, walked down as the pickers
    /// walk it (006311a8). [`World::chain_head`] of a part does not answer that: a deleted part
    /// names no unit before it, while the one before it names it still
    /// ([`World::deleted_unlinks`]).
    pub(crate) fn chain_holds(&self, head: u32, part: u32) -> bool {
        assert!(part < self.unit_count, "a unit of the table");
        let (mut at, mut steps) = (head, 0u32);
        while at != part && steps < CHAIN_MAX {
            let Some(down) = self.chain_next(at) else { return false };
            (at, steps) = (down, steps + 1);
        }
        assert!(steps <= CHAIN_MAX, "a bounded chain");
        at == part
    }

    /// Whether an attack order may name unit `index`: a living one, or a dead part of a chain
    /// whose head lives. A part's death takes those after it along but never unlinks it
    /// (`EEComplexUnit::Kill` 005ed43f writes no `+0x1d0`), and once deleted the living unit
    /// before it names it still ([`World::deleted_unlinks`]); [`World::pick_gate_part`] asks no
    /// part whether it lives, and `DispatchGoal` 005dd463 gives the goal it is handed: so an
    /// airport whose last runway piece was deleted is attacked at that piece's tile when it is
    /// nearest.
    pub(crate) fn stands_or_was_part(&self, index: u32) -> bool {
        let unit = self.units[crate::map::index(index)];
        let head = self.units[crate::map::index(self.chain_head(index))];
        let named = unit.alive
            || (unit.container != 0 && head.alive)
            || (unit.deleted
                && self.kept_units().any(|(_, u)| u.alive && u.next == link_to(unit.id)));
        assert!(named || !unit.alive, "a living unit may always be named");
        let part = unit.deleted || head.id != unit.id;
        assert!(!named || unit.alive || part, "a dead head heads nothing");
        named
    }

    /// The units on `tile`'s list, newest first, that are wall pieces (`CollectUnitsOnTiles`
    /// 0063646b then the `class+0x612` filter), appended to `walls`.
    fn walls_on(&self, tile: (i32, i32), walls: &mut [u32; GATE_PARTS], count: &mut usize) {
        let (Ok(x), Ok(y)) = (u32::try_from(tile.0), u32::try_from(tile.1)) else { return };
        if x >= self.map.side() || y >= self.map.side() {
            return;
        }
        let mut listed = crate::lookup::tile_units();
        let on = self.listed_on((x, y), &mut listed);
        for at in &listed[..on] {
            let unit = self.units[crate::map::index(*at)];
            if *count < GATE_PARTS && self.rules.catalog.in_set(WALL_SET, unit.class) {
                walls[*count] = *at;
                *count += 1;
            }
        }
        assert!(*count <= GATE_PARTS, "at most five pieces kept");
        assert!(on <= listed.len());
    }

    /// Whether a gate fits over the wall piece `wall` in `orientation` (`FUN_006028df`): five
    /// living, finished pieces of its class stand on the line, and the ground under the line
    /// spreads at most 0.6 in height with every tile flat or raised along one side
    /// (`FUN_006036c7`, [`World::gate_ground`]).
    pub fn gate_fits(&self, wall: u32, orientation: u8) -> bool {
        let unit = self.units[crate::map::index(wall)];
        let (x, y) = unit.tile();
        let (Ok(x), Ok(y)) = (i32::try_from(x), i32::try_from(y)) else { return false };
        let Some(tiles) = gate_tiles((x, y), orientation) else {
            return false;
        };
        let mut pieces = 0usize;
        let mut standing = true;
        for tile in tiles {
            let (Ok(tx), Ok(ty)) = (u32::try_from(tile.0), u32::try_from(tile.1)) else {
                return false;
            };
            if tx >= self.map.side() || ty >= self.map.side() {
                return false;
            }
            let mut listed = crate::lookup::tile_units();
            let on = self.listed_on((tx, ty), &mut listed);
            for at in &listed[..on] {
                let piece = self.units[crate::map::index(*at)];
                if piece.class == unit.class {
                    pieces += 1;
                    standing &= piece.alive && piece.hit_points >= 1 && !piece.foundation;
                }
            }
        }
        let fits = standing && pieces == GATE_PARTS && self.gate_ground(&tiles);
        assert!(!fits || pieces == GATE_PARTS, "five pieces");
        assert!((1..=4).contains(&orientation), "an orientation of the four");
        fits
    }

    /// The wall object a person's gate placement for `tech` marks: the placer's `+0x14`, which
    /// `BeginGatePlacement` (0064f86c) takes from the tech with `VectorAtOrDefault_0042e31f(0)`,
    /// the tech's first producer (its last producer when it lists none, which the port does not
    /// keep). Every shipped gate's producer is its wall: tech 3043, the Copper Gate (object
    /// 473), lists object 467 alone, the Copper Wall.
    pub fn gate_wall(&self, tech: i32) -> Option<u16> {
        let tech = crate::techs::find(self.rules.techs, tech)?;
        let count = usize::from(tech.producer_count);
        assert!(count <= crate::techs::PRODUCERS_MAX, "a bounded list");
        let wall = u16::try_from(*tech.producers[..count].first()?).ok()?;
        let present = self.rules.classes.get(usize::from(wall)).is_some_and(|c| c.present);
        present.then_some(wall)
    }

    /// The gate placer's start (`FUN_0060331e`, from its slot 2 at 0063fb76): every one of
    /// `player`'s units of the wall object `wall` (`FUN_006363cd`) over which an odd number of
    /// the four orientations fit ([`World::gate_fits`] for 1 to 4, their exclusive or) is marked
    /// (`+0x33d`, a highlight) with the first that fits (`+0x270`); the line is centred on it, so
    /// the piece marked (`EEGetMiddleOf` of the five) is itself. Fills `marks` in the unit
    /// table's order and returns how many; the marks hold for the placement however the walls
    /// change, until its end clears them (`FUN_00603135`).
    pub fn mark_gate_pieces(&self, player: u8, wall: u16, marks: &mut [GateMark]) -> usize {
        let mut count = 0usize;
        for index in 0..self.unit_count {
            let piece = self.units[crate::map::index(index)];
            if piece.owner != player || piece.class != wall || piece.held || count == marks.len() {
                continue;
            }
            let fits: [bool; 4] = core::array::from_fn(|o| {
                self.gate_fits(index, u8::try_from(o + 1).expect("one of four"))
            });
            let odd = fits.iter().filter(|f| **f).count() % 2 == 1;
            if let (true, Some(first)) = (odd, fits.iter().position(|f| *f)) {
                let orientation = u8::try_from(first + 1).expect("one of four");
                marks[count] = GateMark { id: piece.id, orientation };
                count += 1;
            }
        }
        assert!(count <= marks.len(), "within the caller's room");
        assert!(marks[..count].iter().all(|m| (1..=4).contains(&m.orientation)), "orientations");
        count
    }

    /// The orientation a click on `tile` sends a gate in (`FUN_00603069`, from the placer's
    /// mouse handler 0063fbf4): that of the first unit listed on the tile that is a wall piece
    /// (`class+0x612`, the wall set), standing with hit points, and among `marks`. The order
    /// goes out over that tile (`EEABuild::BuildGate` 004018c7).
    pub fn gate_mark_at(&self, (x, y): (u16, u16), marks: &[GateMark]) -> Option<u8> {
        let tile = (u32::from(x), u32::from(y));
        if tile.0 >= self.map.side() || tile.1 >= self.map.side() {
            return None;
        }
        let mut listed = crate::lookup::tile_units();
        let on = self.listed_on(tile, &mut listed);
        for at in &listed[..on] {
            let piece = self.units[crate::map::index(*at)];
            let wall = self.rules.catalog.in_set(WALL_SET, piece.class);
            if !wall || !piece.alive || piece.hit_points == 0 {
                continue;
            }
            if let Some(mark) = marks.iter().find(|m| m.id == piece.id) {
                assert!((1..=4).contains(&mark.orientation), "an orientation of the four");
                return Some(mark.orientation);
            }
        }
        assert!(on <= listed.len(), "a bounded listing");
        None
    }

    /// Whether `player` may send its gate of `tech`: `EEABuild::BuildGate` (004018c7) asks the
    /// person's `CanBuildTech` (slot 21 at 0055574d) with the tech, the Citizen as producer, a
    /// count of one, the price asked and mode 3 (`crate::can_build`).
    pub fn may_send_gate(&self, player: u8, tech: i32) -> bool {
        let Some(tech) = crate::techs::find(self.rules.techs, tech).copied() else {
            return false;
        };
        let at = (&tech, Some(crate::units::CITIZEN));
        let may = self.can_build_tech(player, at, 1, true, crate::can_build::Limited::Both);
        assert!(may.is_err() || self.player(player).is_some(), "a player of the game");
        assert!(may.is_err() || tech.producer_count > 0, "a tech that lists a producer");
        may.is_ok()
    }

    /// The ground test of `FUN_006036c7` (read from the disassembly) on the gate's tiles, in
    /// part order, stopping at the first that fails: the tile is on the map
    /// (`MapGetTileAtPoint_0040dd00`); its lowest and highest corners (`FUN_0060427f`,
    /// `FUN_006040f1`) lower the running lowest when not above it and raise the running highest
    /// when not below it, from 100 and −100; and 0 or 2 of its corners stand at least 0.4 above
    /// its lowest (`RTSMap::CountRaisedCorners` 00517c10, `rts_engine::map::Map::raised_corners`).
    /// Then the highest less the lowest, unstored, must not exceed 0.6.
    pub(crate) fn gate_ground(&self, tiles: &[(i32, i32); GATE_PARTS]) -> bool {
        let (mut low, mut high) = GROUND_START;
        for &(x, y) in tiles {
            let (Ok(x), Ok(y)) = (u32::try_from(x), u32::try_from(y)) else { return false };
            if self.map.tile(x, y).is_none() {
                return false;
            }
            let corners = [(x, y), (x + 1, y), (x, y + 1), (x + 1, y + 1)];
            let mut heights = [0.0f32; 4];
            for (height, (cx, cy)) in heights.iter_mut().zip(corners) {
                let Some(h) = self.map.vertex_height(cx, cy) else { return false };
                *height = h;
            }
            let lowest = heights.iter().copied().fold(f32::MAX, f32::min);
            let highest = heights.iter().copied().fold(f32::MIN, f32::max);
            let raised = self.map.raised_corners(x, y);
            // `jb` and `ja` skip the store; heights are finite, so these are the same tests.
            if lowest <= low {
                low = lowest;
            }
            if highest >= high {
                high = highest;
            }
            if raised != 0 && raised != 2 {
                return false;
            }
        }
        assert!(low <= GROUND_START.0 && high >= GROUND_START.1, "only lowered and raised");
        assert!(low.is_finite() && high.is_finite(), "heights are numbers");
        f64::from(high) - f64::from(low) <= f64::from(SPREAD_MAX)
    }
}

impl World<'_> {
    /// The gate class tech `tech` makes (`FUN_006022e3`: `GetTechTreeNode` of the id, its
    /// tech's object `+0x6c`, through the class table `DAT_009418a0`), when it is a gate
    /// class: the original reads whatever the id names, the port refuses anything else.
    pub(crate) fn gate_class_of(&self, tech: i32) -> Option<u16> {
        let position = self.rules.techs.binary_search_by_key(&tech, |t| t.id).ok()?;
        let class = u16::try_from(self.rules.techs[position].object).ok()?;
        let kind = self.rules.classes.get(usize::from(class)).filter(|c| c.present)?;
        let gate = kind.unit_class == crate::behavior::gates::GATE_CLASS;
        assert!(position < self.rules.techs.len(), "a tech of the tree");
        assert!(!gate || kind.present, "a present class");
        gate.then_some(class)
    }

    /// Builds a gate of `class` for `player` over the wall pieces on the five tiles centred on
    /// `tile` in `orientation` (`FUN_006022e3`, `EEMBuildGate::Execute` 004b3c04). Each piece,
    /// in tile order, is rebuilt as a part of the gate (`ReplaceUnitWithClass_0062f192`: a new
    /// unit with the piece's share of health, the piece leaving no body); the posts are turned
    /// and set on the lower of their two grounds; the chain is linked; the posts are set Idle
    /// and the doors Closed; and the head takes the smallest share of health of the five, which
    /// may come to 0 or below, a piece's builders having left it so ([`Unit::spent`]).
    /// Returns the parts' ids, part 0 first.
    pub fn build_gate(
        &mut self,
        player: u8,
        class: u16,
        tile: (i32, i32),
        orientation: u8,
    ) -> Result<[u32; GATE_PARTS], GateError> {
        let tiles = gate_tiles(tile, orientation).ok_or(GateError::Orientation)?;
        let gate = self.rules.classes.get(usize::from(class)).filter(|c| c.present);
        if self.player(player).is_none()
            || gate.is_none_or(|c| c.unit_class != crate::behavior::gates::GATE_CLASS)
        {
            return Err(GateError::Class);
        }
        let side = i32::try_from(self.map.side()).expect("a map under 2^31");
        if tiles.iter().any(|&(x, y)| x < 0 || y < 0 || x >= side || y >= side) {
            return Err(GateError::OffMap);
        }
        let (mut walls, mut count) = ([0u32; GATE_PARTS], 0usize);
        for tile in tiles {
            self.walls_on(tile, &mut walls, &mut count);
        }
        if count < GATE_PARTS {
            return Err(GateError::Walls);
        }
        let mut share = 1.0f32;
        let mut parts = [0u32; GATE_PARTS];
        // Built during a tick, the parts join the active list only after its end, when their
        // owner adds them (`crate::active`); the pieces they replace die now.
        for (part, wall) in walls.into_iter().enumerate() {
            let old = self.units[crate::map::index(wall)];
            #[allow(clippy::cast_precision_loss, reason = "hit points far below 2^24")]
            let own =
                old.signed_hit_points() as f32 / self.kind(old.owner, old.class).hit_points as f32;
            if own <= share {
                share = own;
            }
            parts[part] = self.replace_with_class(wall, player, class, tiles[part]);
        }
        self.join_gate(&parts, orientation);
        let head = self.index_of(parts[2]).expect("just built");
        let maximum = self.kind(player, class).hit_points;
        // Stored as an `f32` before it is rounded (006027c4), as a replaced unit's is.
        let health = X87::load((X87::load_double(f64::from(maximum)) * share).store()).round();
        self.unit_mut(head).set_health(i64::from(health));
        assert!(health <= i32::try_from(maximum).unwrap_or(i32::MAX), "a share of the maximum");
        assert!(parts.windows(2).all(|w| w[0] < w[1]), "ids in part order");
        assert!(self.units[crate::map::index(head)].container == 0, "the head");
        Ok(parts)
    }

    /// `ReplaceUnitWithClass_0062f192` for a gate part: a unit of `class` for `player` on
    /// `tile`'s centre with the old unit's share of health (rounded, at least 1), and the old
    /// unit gone without a body, though the original leaves one at exactly 0 hit points standing
    /// (005ed46b) **[gap: `notes/missing_logic.md`]**. Returns the new unit's id.
    fn replace_with_class(
        &mut self,
        old_index: u32,
        player: u8,
        class: u16,
        (x, y): (i32, i32),
    ) -> u32 {
        let old = self.units[crate::map::index(old_index)];
        let builders = self.builders_carried(old_index);
        let old_maximum = self.kind(old.owner, old.class).hit_points;
        let health = replaced_health(
            old.signed_hit_points(),
            old_maximum,
            self.kind(player, class).hit_points,
        );
        #[allow(clippy::cast_precision_loss, reason = "tiles far below 2^24")]
        let centre = (x as f32 + 0.5, y as f32 + 0.5);
        let id = self
            .spawn(player, class, centre.0, centre.1, Some(health))
            .expect("a class and a player of the game, on the map");
        // The part comes from the class factory (`ReplaceUnitForNewOwner_0062f2e5` →
        // `CreateUnitAtTile` 0061ed60): its id took the serial, and `Reset` draws its bob phase.
        // Its `CopyFrom` marks it a copy (`+0x343`).
        let index = self.index_of(id).expect("the part just made");
        self.unit_mut(index).copied = true;
        // The piece's builders too (005ea047). A computer player's gate is made while its line's
        // last piece is being finished, before that piece's builder is counted off it (0060be90,
        // then 0060be9f), so over the middle piece the gate counts that builder for good.
        self.unit_mut(index).builders_kept = builders;
        // It copies the piece's transformation too (005e97fe), over the height the factory gave
        // it (its tile's low corner's, `World::settled_height`): so a door stands where the
        // piece stood. The posts are set on their ground afterwards.
        assert!(old.z.is_finite(), "a height");
        self.unit_mut(index).z = old.z;
        // Its health is set as computed (`SetHitPoints_00616f30`, from 0062f192), over the
        // class's own maximum when the player's has been raised: a placed unit is held to the
        // former.
        self.unit_mut(index).hit_points = health;
        if let Some(phase) = self.reset_drawn(class, true) {
            self.unit_mut(index).attitude.bob_phase = phase;
        }
        self.face(id, old.yaw);
        // `CopyFrom` takes the piece's contagion marks (`World::afflictions`).
        self.unit_mut(index).afflictions = old.afflictions;
        // A finished part is gained as it is made (`SetConstructionFinished(1, 0, 1)` at the end
        // of `ReplaceUnitForNewOwner_0062f2e5`), so it joins its owner's towns here and again
        // when it is added. The piece's kill then takes its tile out of its own owner's towns:
        // over another player's piece the tile stays.
        self.rebuilt_gained_alone(index);
        // `EEPhysics::QueueUnitSwap` (0054770c) before the kill (`crate::unit_swaps`).
        self.queue_unit_swap(old.id, id);
        // ORIGINAL BUG: `Kill` (005ed46b) asks for hit points other than 0, so a piece its
        // builders left at exactly 0 stands on under the gate.
        let killed = old.alive && old.signed_hit_points() != 0;
        if killed {
            self.units[crate::map::index(old_index)].hit_points = 0;
            self.kill_as(old_index, crate::units::Killed::Replaced);
        }
        let left = &self.units[crate::map::index(old_index)];
        assert!(!left.alive || left.signed_hit_points() == 0, "the piece is gone");
        assert_eq!(id >> 24, u32::from(player), "the builder's part");
        id
    }

    /// Links a new gate's parts and sets them up (the rest of `FUN_006022e3`): the posts' yaw,
    /// animation and height, the chain from the head (2, 1, 3, 0, 4), the posts Idle and the
    /// doors Closed, without their entries.
    fn join_gate(&mut self, parts: &[u32; GATE_PARTS], orientation: u8) {
        let slots: [u32; GATE_PARTS] =
            core::array::from_fn(|p| self.index_of(parts[p]).expect("just built"));
        for (part, slot) in slots.into_iter().enumerate() {
            self.dress_part(slot, part, orientation);
        }
        // Both posts at the lower of their two grounds (`GETerrainMesh::GetMeshZ`).
        let ground = |world: &Self, slot: u32| {
            let unit = world.units[crate::map::index(slot)];
            world.map.height_at(unit.x, unit.y).unwrap_or(0.0)
        };
        let (zero, four) = (ground(self, slots[0]), ground(self, slots[4]));
        let low = if four < zero { four } else { zero };
        self.units[crate::map::index(slots[4])].z = low;
        self.units[crate::map::index(slots[0])].z = low;
        for (part, container) in [(4, 0), (0, 3), (3, 1), (1, 2)] {
            self.set_container(slots[part], Some(slots[container]));
        }
        for (part, action) in [(4, 0), (0, 0), (3, 1), (1, 1), (2, 1)] {
            let id = if action == 0 {
                crate::behavior::action::IDLE
            } else {
                crate::behavior::gate::CLOSED
            };
            if self.scripted(slots[part]) {
                self.units[crate::map::index(slots[part])].action = id;
            }
        }
        assert_eq!(self.gate_part(slots[2], 0), Some(slots[0]), "the chain walks back");
        assert_eq!(self.gate_part(slots[2], 1), Some(slots[1]), "to every part");
    }

    /// `FUN_006029ef` for part `part` of a gate in `orientation`, at unit `slot`: graphic
    /// animation 9 for a straight gate's posts, 10 for a diagonal one's, 11 for the doors,
    /// started from its first frame; the posts turned to their yaws.
    fn dress_part(&mut self, slot: u32, part: usize, orientation: u8) {
        assert!(part < GATE_PARTS, "five parts");
        assert!((1..=4).contains(&orientation), "an orientation of the four");
        let post = part == 0 || part == 4;
        self.start_animation(slot, gate_look(post, orientation), false);
        if post {
            let id = self.units[crate::map::index(slot)].id;
            self.face(id, POST_YAWS[usize::from(orientation - 1)][part / 4]);
        }
    }

    /// The orientation of the gate unit `head` heads (`+0x270`, which the port does not keep),
    /// from the tiles of its posts: part 4 stands four steps along the line from part 0.
    pub(crate) fn gate_orientation(&self, head: u32) -> Option<u8> {
        let tile = |at: u32| {
            let (x, y) = self.units[crate::map::index(at)].tile();
            (i64::from(x), i64::from(y))
        };
        let (zero, four) = (tile(self.gate_part(head, 0)?), tile(self.gate_part(head, 4)?));
        let orientation = match (four.0 - zero.0, four.1 - zero.1) {
            (4, 0) => 1,
            (0, 4) => 2,
            (-4, 4) => 3,
            (4, 4) => 4,
            _ => return None,
        };
        assert!(gate_tiles((0, 0), orientation).is_some(), "one of the four");
        assert!(head < self.unit_count, "a unit of the table");
        Some(orientation)
    }

    /// The gate class's slot 8 (`EEUCGate::virtual_8` 00601fc5), which `ReplaceUnitWithClass`
    /// calls on the old class when it replaces a chain's head, as a tech converting the gate's
    /// class does (`TechEffectConvertUnits` 005ba59d, which converts only units heading their
    /// chain or in none): parts 0, 1, 3 and 4 are each replaced by a unit of the new head's
    /// class with their own share of health, turned and animated anew for the gate's
    /// orientation, and linked again in the same order; the posts are set Idle and the doors to
    /// the head's action, without entries. A part replaced is killed (slot 24), and
    /// `EEComplexUnit::Kill` (005ed43f, at 005ed61d) kills the unit after it (`+0x1d0`) too: old
    /// part 0 takes part 4 with it, and part 1 part 3 ([`World::part_killed_after`]). So parts 3
    /// and 4 are already dead when their turn comes, a share of nothing, and stand with 1 hit
    /// point (NeoEE, mixed game 5002, tick 8,126). The port converts them in place, each taking the new
    /// unit's id and its place at the back of the active list at the tick's end
    /// (`crate::rebuilt`).
    pub(crate) fn rebuild_gate(&mut self, head: u32, class: u16) {
        let Some(orientation) = self.gate_orientation(head) else { return };
        let parts = [0u8, 1, 3, 4].map(|part| self.gate_part(head, part));
        for (part, at) in [0usize, 1, 3, 4].into_iter().zip(parts) {
            let Some(at) = at else { continue };
            let old = self.units[crate::map::index(at)];
            let (old_maximum, owner) = (self.kind(old.owner, old.class).hit_points, old.owner);
            let dead = part >= 3;
            let left = if dead { 0 } else { old.signed_hit_points() };
            let health = replaced_health(left, old_maximum, self.kind(owner, class).hit_points);
            self.sight(at, false);
            // Each part is made anew (`ReplaceUnitWithClass_0062f192`), in part order.
            let complex = self.rebuild_as_new(at, owner, class);
            self.carry_reload(at, (owner, old.class), (owner, class));
            self.rebuilt_from(at, &old, class);
            self.queue_replaced(&old, at, complex);
            let unit = &mut self.units[crate::map::index(at)];
            (unit.class, unit.order) = (class, crate::units::Order::Idle);
            unit.set_health(i64::from(health));
            self.moved(at);
            self.rebuilt_afresh(at, &old);
            self.sight(at, true);
            // Each finished part is gained again (`ReplaceUnitForNewOwner_0062f2e5`), moving
            // the units off its footprint (`crate::eviction`) and joining its towns; then the
            // old part is killed, leaving them (`crate::rebuilt`).
            self.rebuilt_gained_alone(at);
            if !dead {
                self.rebuilt_old_leaves_towns(at, old);
            }
            self.rebuilt_old_leaves_records(at, old);
            if let Some(after) = parts[if part == 0 { 3 } else { 2 }].filter(|_| !dead) {
                self.part_killed_after(after);
            }
            self.keeper_rebuilt(at, &old);
            self.drop_unsuited_goals(at);
            self.dress_part(at, part, orientation);
        }
        let action = self.units[crate::map::index(head)].action;
        for (part, at) in [0usize, 1, 3, 4].into_iter().zip(parts) {
            let Some(at) = at.filter(|a| self.scripted(*a)) else { continue };
            let post = part == 0 || part == 4;
            self.units[crate::map::index(at)].action =
                if post { crate::behavior::action::IDLE } else { action };
        }
        assert_eq!(self.units[crate::map::index(head)].class, class, "the head converted first");
        assert!(parts.iter().flatten().all(|p| self.units[crate::map::index(*p)].class == class));
    }
}

impl World<'_> {
    /// Old gate part `index`, still to be replaced, dies with the part before it: its owner's
    /// `OnUnitKilled` runs now (slot 49, from 005ed43f), before the part made in its place is
    /// gained, so it leaves its towns and its computer player's records first.
    fn part_killed_after(&mut self, index: u32) {
        let old = self.units[crate::map::index(index)];
        assert!(old.container != 0, "a part after another");
        self.rebuilt_old_leaves_towns(index, old);
        self.computer_lost(index);
        assert!(self.units[crate::map::index(index)].id == old.id, "still the old part");
    }
}

/// The health `ReplaceUnitWithClass_0062f192` gives a new unit: the old unit's share of its
/// maximum (`hit_points / old_maximum`) times the new maximum, to the nearest, at least 1. The
/// product is stored as an `f32` before it is rounded (`fstp`, `fld`, `fistp`, 0062f1c8 and
/// 0062f1e7), so a share that comes to a half is a half again and goes to the even number. It is
/// worked out twice: from the unstored share to ask whether it is above 1 (0062f1c6), and from
/// the share stored as an `f32` for the health (0062f1e4). The hit points are the signed word: a
/// building at 0 or below ([`Unit::spent`]) is replaced by one with 1.
pub(crate) fn replaced_health(hit_points: i64, old_maximum: u32, new_maximum: u32) -> u32 {
    let whole = |value: u32| X87::load_double(f64::from(value));
    let held = i32::try_from(hit_points).expect("the original's word");
    let share = X87::load_double(f64::from(held)) / whole(old_maximum.max(1));
    let rounded = |product: X87| X87::load(product.store()).round();
    let above = rounded(whole(new_maximum) * share) > 1;
    let health = if above { rounded(whole(new_maximum) * share.store()) } else { 1 };
    let health = u32::try_from(health.max(1)).unwrap_or(1);
    assert!(health >= 1, "at least one");
    assert!(share.double() >= 0.0 || health == 1, "a share");
    health
}

impl World<'_> {
    /// Links the loaded unit `id` to the units its file names before and after it
    /// (`EEComplexUnit::Restore` 005e191d keeps `+0x1cc` and `+0x1d0` by id, -1 for none, and
    /// `ResolveReferences` 005e6024 finds them): a link to a unit the world lacks, or to one
    /// that is no complex unit (its cast fails), is dropped. An id of 0 is looked up as any
    /// other. Returns whether `id` is one of the world's units.
    pub fn link_loaded(&mut self, id: u32, container: u32, next: u32) -> bool {
        let Some(index) = self.index_of(id) else { return false };
        let named = |world: &Self, other: u32| {
            let complex = |u: &&Unit| crate::units::is_complex(world.class_of(u), u.class);
            let unit = world.unit(other).filter(|_| other != id).filter(complex);
            unit.map_or(0, |u| link_to(u.id))
        };
        let (container, next) = (named(self, container), named(self, next));
        let unit = &mut self.units[crate::map::index(index)];
        (unit.container, unit.next) = (container, next);
        assert!(
            linked_id(self.units[crate::map::index(index)].container) != Some(id),
            "not its own"
        );
        assert!(linked_id(self.units[crate::map::index(index)].next) != Some(id), "not its own");
        true
    }

    /// Once every loaded unit is linked: a scripted unit in a chain takes the action its place
    /// gives it (a gate's head and doors Closed, its posts Idle). Returns whether it did.
    pub fn settle_loaded_part(&mut self, id: u32) -> bool {
        let Some(index) = self.index_of(id) else { return false };
        let unit = self.units[crate::map::index(index)];
        if (unit.container == 0 && unit.next == 0) || !unit.alive || !self.scripted(index) {
            return false;
        }
        let first = self.initial_action(&unit);
        self.units[crate::map::index(index)].action = first;
        assert!(first != 0, "a scripted unit is in an action");
        assert_eq!(self.units[crate::map::index(index)].id, id);
        true
    }
}

/// A gate's passage.
impl World<'_> {
    /// Whether the gate parts on tile `(x, y)` let `mover` through (`EEComplexUnit::RefusesPassage_005ec317`,
    /// the unit's slot 18, for each living gate part listed on the tile; `notes/world.md`
    /// 3.3.1). A part refuses when its chain's head is frozen, or when it is a post. A door
    /// lets anyone through unless it is itself in Closed; Closed, it lets through its owner's
    /// units and those its owner is not at war with while it is not locked, and enemy Trojan
    /// Horses (object 209). A part with no hit points, or no part at all, lets anything by.
    pub(crate) fn gate_lets_through(&self, mover: Option<&Unit>, (x, y): (u32, u32)) -> bool {
        if x >= self.map.side() || y >= self.map.side() || !self.map.gated(x, y) {
            return true;
        }
        let mut listed = crate::lookup::tile_units();
        let on = self.listed_on((x, y), &mut listed);
        let mut lets = true;
        for at in &listed[..on] {
            let part = self.units[crate::map::index(*at)];
            let gate = self.class_of(&part).unit_class == crate::behavior::gates::GATE_CLASS;
            if !gate || !part.alive || part.hit_points == 0 || part.held {
                continue;
            }
            lets &= self.door_lets_through(*at, mover);
        }
        assert!(on <= listed.len());
        assert!(x < self.map.side(), "a tile of the map");
        lets
    }

    /// One gate part's answer for [`World::gate_lets_through`].
    pub(crate) fn door_lets_through(&self, at: u32, mover: Option<&Unit>) -> bool {
        let part = self.units[crate::map::index(at)];
        let head = self.units[crate::map::index(self.chain_head(at))];
        if head.frozen || self.gate_post(at) {
            return false;
        }
        if part.action != crate::behavior::gate::CLOSED {
            return true;
        }
        let Some(mover) = mover else { return false };
        let friend = mover.owner == part.owner || !self.at_war(part.owner, mover.owner);
        let lets = (friend && !part.locked) || (!friend && mover.class == TROJAN_HORSE);
        assert!(part.action == crate::behavior::gate::CLOSED, "only a closed door asks");
        assert!(!lets || friend || mover.class == TROJAN_HORSE);
        lets
    }
}

/// The attack and repair goals' hooks on gates.
impl World<'_> {
    /// TargetIsSpecialEnemy (2055, `EEUGAttackUnit::TargetIsOpenGate_0060b175`): the attack
    /// goal's target is a door of a gate whose head is not Closed.
    pub(crate) fn target_is_open_gate(&self, unit: &Unit) -> bool {
        let crate::behavior::Target::Unit { id, .. } = unit.goal.target else { return false };
        let Some(target) = self.index_of(id) else { return false };
        let open = self.open_door(target);
        assert!(!open || self.class_of(&self.units[crate::map::index(target)]).unit_class == 25);
        assert!(id != unit.id || !open, "never itself");
        open
    }

    /// ChangeTargetForSpecialEnemy's entry (2031, the attack goal's hook,
    /// `EEUGAttackUnit::RetargetGate_0060af6f`): a gate target becomes the part
    /// [`World::pick_gate_part`] picks for the attacker (`EEUGAttackUnit::SetTarget_0060b544`,
    /// which keeps the new target's tile).
    pub(crate) fn retarget_gate(&mut self, index: u32) {
        let unit = self.units[crate::map::index(index)];
        let crate::behavior::Target::Unit { id, .. } = unit.goal.target else { return };
        let Some(target) = self.index_of(id) else { return };
        let gate = self.class_of(&self.units[crate::map::index(target)]).unit_class;
        if gate != crate::behavior::gates::GATE_CLASS {
            return;
        }
        let Some(part) = self.pick_gate_part(index, target) else { return };
        let picked = self.units[crate::map::index(part)];
        let tile = self.attack_tile(&picked);
        let count = self.sidesteps(&unit);
        self.units[crate::map::index(index)].goal.target =
            crate::behavior::Target::Unit { id: picked.id, tile };
        self.sidesteps_follow(index, count);
        assert!(!self.open_door(part), "never an open door");
        assert_eq!(gate, crate::behavior::gates::GATE_CLASS);
    }

    /// RepairIsSpecialUnit (4037, `EEUGBuildRepair::RepairIsSpecialUnit` 0060c927): the build
    /// goal's site is a gate's door in an action other than Closed. It reads the site's own
    /// action, where the attack's test reads the head's.
    pub(crate) fn repair_is_open_gate(&self, unit: &Unit) -> bool {
        let crate::behavior::Target::Build { site, .. } = unit.goal.target else { return false };
        let Some(at) = self.index_of(site) else { return false };
        let found = self.units[crate::map::index(at)];
        let open = self.class_of(&found).unit_class == crate::behavior::gates::GATE_CLASS
            && !self.gate_post(at)
            && found.action != crate::behavior::gate::CLOSED;
        assert!(!open || found.id == site);
        assert!(site != unit.id || !open, "never itself");
        open
    }

    /// ChangeTargetForSpecialRepair's entry (4031, `EEUGBuildRepair::EnterChangeTargetForSpecialRepair`
    /// 0060c0f5): a gate site becomes the part [`World::pick_gate_part`] picks for the citizen
    /// (`EEUGBuildRepair::ReplaceUnit` 0060d759, when the part is its owner's or an ally's).
    pub(crate) fn retarget_repair(&mut self, index: u32) {
        let unit = self.units[crate::map::index(index)];
        let crate::behavior::Target::Build { site, repair, work, class } = unit.goal.target else {
            return;
        };
        let Some(at) = self.index_of(site) else { return };
        let found = self.units[crate::map::index(at)];
        if self.class_of(&found).unit_class != crate::behavior::gates::GATE_CLASS {
            return;
        }
        let Some(part) = self.pick_gate_part(index, at) else { return };
        let picked = self.units[crate::map::index(part)];
        // A part of another owner at war with the citizen's empties the goal's site
        // (`ReplaceUnit` 0060d759 stores null), so BuildingDestroyed (2001) ends it.
        let kept = picked.owner == unit.owner || !self.at_war(unit.owner, picked.owner);
        let named = site;
        let site = if kept { picked.id } else { crate::behavior::NO_SITE };
        if work.counted {
            self.builder_moved(at, Some(named), site);
        }
        // The goal's point stays as it was: a standing point stored, else the one it was made
        // with from the site (`GetDestination` 0060bec0 then leads to it).
        if !kept && unit.approach.is_none() {
            self.units[crate::map::index(index)].approach = Some(self.build_made_point(&found));
        }
        self.units[crate::map::index(index)].goal.target =
            crate::behavior::Target::Build { site, repair, work, class };
        assert!(!self.open_door(part), "never an open door");
        assert!(picked.alive || !found.alive || picked.id != found.id);
    }
}

/// Whether `unit` heads a gate's chain: it has a part after it and none before
/// (`EEUCGate::InitializeUnit` 006032cc, `EEUCGate::UpdateUnit` 00603790).
pub(crate) fn heads_chain(unit: &Unit) -> bool {
    let heads = unit.container == 0 && unit.next != 0;
    assert!(!heads || linked_id(unit.next) != Some(unit.id), "a chain of two or more");
    assert!(heads == (unit.container == 0 && unit.next != 0));
    heads
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::behavior::gate;
    use crate::behavior::gates::tests::{GATE, WALL, gate_at, gate_fixture, with_gate};

    /// The fixture's tech whose object is class 4, the gate class here.
    const GATE_TECH: i32 = 9200;

    /// A converted unit's health (0062f192), with the shares that come to a half: 1 of 100
    /// is 1.5 of 150, 7 are 10.5 and 13 are 19.5. The stored share is a little off, but the
    /// product stored as an `f32` (0062f1e7) is the half itself, which `fistp` takes to the even
    /// number: 2, 10 and 20, where the product left on the stack gives 1, 11 and 19.
    #[test]
    fn a_converted_units_half_goes_to_the_even_number() {
        for (hit_points, health) in [(1, 2), (7, 10), (13, 20), (100, 150), (50, 75)] {
            assert_eq!(replaced_health(hit_points, 100, 150), health, "{hit_points} of 100");
        }
        assert_eq!(replaced_health(1, 1000, 100), 1, "at least one");
    }

    /// A new gate's head takes the smallest share (`FUN_006022e3`): 13 of 100 are 19.5 of 150,
    /// a half once the product is stored as an `f32` (006027c4), so 20.
    #[test]
    fn a_gate_heads_half_goes_to_the_even_number() {
        with_gate(|world| {
            for p in 0..5u8 {
                let health = if p == 3 { 13 } else { 100 };
                world.spawn(1, WALL, f32::from(p) + 4.5, 5.5, Some(health)).unwrap();
            }
            world.stats_mut(1, GATE).hit_points = 150;
            let parts = world.build_gate(1, GATE, (6, 5), 1).unwrap();
            assert_eq!(world.unit(parts[2]).unwrap().hit_points, 20);
        });
    }

    /// Over pieces their builders left at no hit points ([`Unit::spent`]): each part has 1 at
    /// least (0062f192), the head the least share as it is, below 0 (006027c4), and the piece at
    /// exactly 0, which `Kill` passes over (005ed46b), stands on under its part. A gate so left is
    /// not converted (005ba59d).
    #[test]
    fn a_gate_over_spent_pieces_starts_below_nothing() {
        with_gate(|world| {
            let mut pieces = [0u32; GATE_PARTS];
            for (p, health) in (0u8..).zip([100i64, 0, 100, -10, 100]) {
                let id = world.spawn(1, WALL, f32::from(p) + 4.5, 5.5, None).unwrap();
                let index = world.index_of(id).unwrap();
                world.unit_mut(index).set_health(health);
                pieces[usize::from(p)] = id;
            }
            let full = i64::from(world.kind(1, WALL).hit_points);
            let maximum = i64::from(world.kind(1, GATE).hit_points);
            let parts = world.build_gate(1, GATE, (6, 5), 1).unwrap();
            let head = *world.unit(parts[2]).unwrap();
            assert!(head.spent(), "the head stands with none");
            assert!((head.signed_hit_points() * full + 10 * maximum).abs() <= full, "its share");
            assert_eq!(world.unit(parts[1]).unwrap().hit_points, 1, "one at least");
            assert_eq!(world.unit(parts[3]).unwrap().hit_points, 1, "one at least");
            assert!(world.unit(pieces[1]).is_some_and(|u| u.spent()), "stands on");
            assert!(world.unit(pieces[3]).is_none_or(|u| !u.alive), "killed");
            world.convert_units(1, i32::from(GATE), i32::from(GATE + 1));
            assert_eq!(*world.unit(parts[2]).unwrap(), head, "not converted");
            for _ in 0..3 {
                world.step();
            }
            assert!(world.unit(parts[2]).unwrap().spent(), "and goes on");
        });
    }

    /// A gate made over its middle piece as that piece is finished copies its count of builders
    /// (005ea047) before the builder is counted off the piece (0060be9f): it counts one for good,
    /// so its first repairer works as one of two (NeoEE's deathmatch game 1111, tick 33,971,
    /// 338 points of 45,000 where one alone gives 450). A builder of another piece leaves the
    /// gate none.
    #[test]
    fn a_gate_made_as_its_middle_piece_is_finished_keeps_the_builder() {
        for (middle, kept) in [(true, 1), (false, 0)] {
            with_gate(|world| {
                let pieces: [u32; GATE_PARTS] = core::array::from_fn(|p| {
                    let x = f32::from(u8::try_from(p).unwrap()) + 4.5;
                    world.spawn(1, WALL, x, 5.5, None).unwrap()
                });
                let citizen = world.spawn(1, 2, 3.5, 3.5, None).unwrap();
                let by = world.index_of(citizen).unwrap();
                let site = pieces[if middle { 2 } else { 1 }];
                let target = crate::behavior::Target::build(site, false, WALL);
                world.unit_mut(by).goal =
                    crate::behavior::Goal { target, player: false, attempts: 0 };
                let _ = world.count_builder(by);
                assert_eq!(world.builders_counted(site), 1, "at work");
                world.added.ticking = true;
                let parts = world.build_gate(1, GATE, (6, 5), 1).unwrap();
                world.unit_mut(by).goal = crate::behavior::Goal::default();
                world.add_pending_units();
                world.added.ticking = false;
                world.apply_unit_swaps();
                assert_eq!(world.builders_counted(parts[2]), kept, "middle: {middle}");
            });
        }
    }

    /// A citizen repairing an outer wall piece as a gate takes its place goes on to the gate, on
    /// which it never counts itself again (`+0x58` stays, 0060d7a5), and the gate's head copied
    /// the middle piece's count, none: so its actions are of 3 / (0 + 2) of its rate, where one
    /// counted gives 3 / (1 + 2) (0060bf56). A gate with no builder counted counts the next
    /// repairer as one, though this one was counted off the head at the end (0060bd19).
    #[test]
    fn a_gate_over_a_wall_under_repair_counts_no_builder() {
        with_gate(|world| {
            let pieces: [u32; GATE_PARTS] = core::array::from_fn(|p| {
                let x = f32::from(u8::try_from(p).unwrap()) + 4.5;
                world.spawn(1, WALL, x, 5.5, Some(50)).unwrap()
            });
            let citizen = world.spawn(1, 2, 3.5, 3.5, None).unwrap();
            let by = world.index_of(citizen).unwrap();
            let repair = |site| {
                let target = crate::behavior::Target::build(site, true, WALL);
                crate::behavior::Goal { target, player: true, attempts: 0 }
            };
            world.stats_mut(1, 2).repair_rate = 1.6;
            world.unit_mut(by).goal = repair(pieces[1]);
            let _ = world.count_builder(by);
            world.added.ticking = true;
            let parts = world.build_gate(1, GATE, (6, 5), 1).unwrap();
            world.add_pending_units();
            world.added.ticking = false;
            world.apply_unit_swaps();
            let goal = world.units()[by as usize].goal;
            assert_eq!(goal.target.build_site(), Some(parts[1]), "on to the gate");
            assert!(world.count_builder(by).counted, "counted already");
            assert_eq!(world.builders_counted(parts[2]), 0, "but not on the gate");
            let head = world.index_of(parts[2]).unwrap();
            let (alone, step) =
                (world.repair_step(head, by, true), world.repair_step(head, by, false));
            assert_eq!(step, (alone * 3).div_ceil(2), "three halves of one's");
            // Moved on to the head, it is counted off a count of none.
            world.builder_moved(head, Some(parts[1]), parts[2]);
            world.unit_mut(by).goal = crate::behavior::Goal::default();
            assert_eq!(world.builders_counted(parts[2]), 0, "none left");
            world.unit_mut(by).goal = repair(parts[2]);
            assert!(!world.count_builder(by).counted, "a new goal");
            assert_eq!(world.builders_counted(parts[2]), 1, "the next is one");
        });
    }

    /// Each part joins its owner's towns as it is made, before its piece leaves its own owner's
    /// (0062f2e5, 005ed43f). The builder's four pieces take their tiles with them, the tile of
    /// player 2's piece stays with the builder, and player 2's town is gone (NeoEE's powers game
    /// 901, tick 15595, where that tile's patrol point was made at once).
    #[test]
    fn a_gate_over_anothers_piece_keeps_that_tile_in_its_town() {
        with_gate(|world| {
            world.start_towns();
            for p in 0..5u8 {
                let owner = if p == 3 { 2 } else { 1 };
                let piece = world.spawn(owner, WALL, f32::from(p) + 4.5, 5.5, None).unwrap();
                let index = world.index_of(piece).unwrap();
                world.town_gained(index);
            }
            let tiles = |world: &World<'_>, player: u8| {
                world.town_list(player).towns().iter().map(|t| t.tiles).sum::<u16>()
            };
            assert_eq!((tiles(world, 1), tiles(world, 2)), (4, 1), "a tile a piece");
            world.build_gate(1, GATE, (6, 5), 1).unwrap();
            assert_eq!((tiles(world, 1), tiles(world, 2)), (1, 0), "only the other's tile");
        });
    }

    /// Every part of a gate built by a player whose gates have more hit points than their class
    /// takes its wall's share of the player's maximum (0062f192 reads the new unit's stats
    /// `+0x144`), not of the class's: a wonder or a civilization that raises walls by half gives
    /// 1500 of a class of 1000, as NeoEE gave 21000 of 14000 (hunt seed 20002, tick 2304).
    #[test]
    fn a_gates_parts_take_the_players_raised_hit_points() {
        with_gate(|world| {
            for p in 0..5u8 {
                world.spawn(1, WALL, f32::from(p) + 4.5, 5.5, None).unwrap();
            }
            let base = world.class(GATE).unwrap().hit_points;
            world.stats_mut(1, GATE).hit_points = base / 2 * 3;
            let parts = world.build_gate(1, GATE, (6, 5), 1).unwrap();
            let health = parts.map(|part| world.unit(part).unwrap().hit_points);
            assert_eq!(health, [base / 2 * 3; 5], "every part, not the head alone");
        });
    }

    /// The five tiles of each orientation, as `EEGetWallGateTiles` lists them, and the
    /// placement's ghosts on parts 0, 2 and 4 with the posts' yaws.
    #[test]
    fn gate_tiles_follow_the_four_lines() {
        let at = (10, 20);
        assert_eq!(gate_tiles(at, 1).unwrap(), [(8, 20), (9, 20), (10, 20), (11, 20), (12, 20)]);
        assert_eq!(gate_tiles(at, 2).unwrap(), [(10, 18), (10, 19), (10, 20), (10, 21), (10, 22)]);
        assert_eq!(gate_tiles(at, 3).unwrap(), [(12, 18), (11, 19), (10, 20), (9, 21), (8, 22)]);
        assert_eq!(gate_tiles(at, 4).unwrap(), [(8, 18), (9, 19), (10, 20), (11, 21), (12, 22)]);
        assert_eq!(gate_tiles(at, 0), None);
        assert_eq!(gate_tiles(at, 5), None);
        let ghost = gate_ghost((10, 20), 2).unwrap();
        assert_eq!(ghost.map(|(at, _)| at), [(10.5, 18.5), (10.5, 20.5), (10.5, 22.5)], "0, 2, 4");
        assert_eq!(ghost.map(|(_, yaw)| yaw), [0.0, 0.0, core::f32::consts::PI], "the posts' yaws");
        assert_eq!(gate_ghost((1, 1), 1), None, "off the low edge");
    }

    /// A gate built over five wall pieces: the pieces are gone without bodies, the parts' ids
    /// follow one another in tile order, the chain runs from the middle (2, 1, 3, 0, 4) as the
    /// campaigns' gates do, the posts idle and the doors are Closed, `GetPart` finds each part,
    /// and the head has the smallest share of health of the five (a piece at 40 of 100: 40% of
    /// the gate's 1000). Too few pieces refuse the build.
    #[test]
    fn a_gate_is_built_over_five_wall_pieces() {
        with_gate(|world| {
            assert!(world.gate_fits(0, 1) || world.units().is_empty());
            let pieces: [u32; 5] = core::array::from_fn(|p| {
                #[allow(clippy::cast_precision_loss, reason = "a small map")]
                let x = (4 + p) as f32 + 0.5;
                world.spawn(1, WALL, x, 5.5, Some(if p == 3 { 40 } else { 100 })).unwrap()
            });
            let first = world.index_of(pieces[0]).unwrap();
            assert!(!world.gate_fits(first, 1), "one piece is hurt: still five standing");
            assert_eq!(world.build_gate(1, GATE, (6, 5), 2), Err(GateError::Walls));
            let parts = world.build_gate(1, GATE, (6, 5), 1).unwrap();
            assert!(
                pieces.iter().all(|p| world.unit(*p).is_none_or(|u| !u.alive && u.corpse == 0))
            );
            assert!(parts.windows(2).all(|w| w[1] == w[0] + 1), "consecutive ids: {parts:x?}");
            let unit = |p: usize| *world.unit(parts[p]).unwrap();
            let links: [(u32, u32); 5] =
                core::array::from_fn(|p| (unit(p).container, unit(p).next));
            assert_eq!(
                links,
                [
                    (parts[3], parts[4]),
                    (parts[2], parts[3]),
                    (0, parts[1]),
                    (parts[1], parts[0]),
                    (parts[0], 0)
                ]
            );
            let actions: [u16; 5] = core::array::from_fn(|p| unit(p).action);
            let (idle, closed) = (crate::behavior::action::IDLE, gate::CLOSED);
            assert_eq!(actions, [idle, closed, closed, closed, idle]);
            let head = world.index_of(parts[2]).unwrap();
            for part in 0..5u8 {
                let found = world.gate_part(head, part).map(|i| world.units()[i as usize].id);
                assert_eq!(found, Some(parts[usize::from(part)]), "part {part}");
            }
            let posts: [bool; 5] =
                core::array::from_fn(|p| world.gate_post(world.index_of(parts[p]).unwrap()));
            assert_eq!(posts, [true, false, false, false, true]);
            let maximum = world.kind(1, GATE).hit_points;
            assert_eq!(unit(2).hit_points, maximum * 2 / 5, "the smallest share");
            assert_eq!(unit(3).hit_points, maximum * 2 / 5, "its own piece's share");
            assert_eq!(unit(0).hit_points, maximum, "a whole piece's");
        });
    }

    /// A gate's doors stand at the height of the wall pieces they replace, whose transformation
    /// `CopyFrom` gives them (005e97fe, from `ReplaceUnitForNewOwner_0062f2e5`), not at their
    /// tile's low corner, and the posts on the ground. In NeoEE's town battle 2 a door beside a
    /// hill stood at 0.204124, as its piece had, over a corner at 0.408248; the port's stood on
    /// the corner, so a shot from the level did four fifths of its damage.
    #[test]
    fn a_gates_doors_keep_their_pieces_heights() {
        with_gate(|world| {
            let row = world.map().side() + 1;
            assert!(world.map_mut().restore_height(5 * row + 7, 0.408_248));
            let pieces: [u32; 5] = core::array::from_fn(|p| {
                #[allow(clippy::cast_precision_loss, reason = "a small map")]
                let x = (4 + p) as f32 + 0.5;
                world.spawn(1, WALL, x, 5.5, None).unwrap()
            });
            let door = world.index_of(pieces[3]).unwrap();
            world.unit_mut(door).z = 0.204_124;
            let post = world.index_of(pieces[0]).unwrap();
            world.unit_mut(post).z = 0.3;
            let parts = world.build_gate(1, GATE, (6, 5), 1).unwrap();
            let height = |p: usize| world.unit(parts[p]).unwrap().z;
            assert_eq!(height(3), 0.204_124, "the door's piece's");
            assert_eq!([height(0), height(4)], [0.0, 0.0], "the posts on the ground");
        });
    }

    /// The world's first unit, gaia's of id 0, is chained as any other (`SetContainer_005f0533`
    /// links pointers), a file's link to it is found (-1 alone is none, `ResolveReferences`
    /// 005e6024), and a rebuild's new unit takes its place: as the head and as a part.
    #[test]
    fn the_unit_of_id_0_is_chained() {
        with_gate(|world| {
            let ids: [u32; 3] = core::array::from_fn(|p| {
                #[allow(clippy::cast_precision_loss, reason = "a small map")]
                let x = (4 + p) as f32 + 0.5;
                world.spawn(0, WALL, x, 5.5, None).unwrap()
            });
            assert_eq!(ids[0], 0, "the world's first unit");
            let slot = ids.map(|id| world.index_of(id).unwrap());
            world.set_container(slot[1], Some(slot[0]));
            world.set_container(slot[2], Some(slot[1]));
            assert_eq!(world.chain_container(slot[1]), Some(slot[0]));
            assert_eq!(world.chain_head(slot[2]), slot[0], "it heads the chain");
            assert_eq!(world.chain_last(slot[0]), slot[2]);
            assert!(!heads_chain(world.unit(ids[1]).unwrap()), "a part");
            // The same links as a file holds them, then with the first unit a part.
            for (id, container, next) in [(0, u32::MAX, 1), (1, 0, 2), (2, 1, u32::MAX)] {
                assert!(world.link_loaded(id, container, next));
            }
            assert_eq!(world.chain_head(slot[2]), slot[0], "id 0 is looked up");
            assert_eq!(world.unit(0).unwrap().container, 0, "-1 is none");
            for (id, container, next) in [(1, u32::MAX, 0), (0, 1, 2), (2, 0, u32::MAX)] {
                assert!(world.link_loaded(id, container, next));
            }
            assert_eq!(world.chain_next(slot[1]), Some(slot[0]));
            assert_eq!(world.chain_last(slot[1]), slot[2]);
            world.repoint_chains(0, 77);
            assert_eq!((world.units()[1].next, world.units()[2].container), (77, 77));
        });
    }

    /// `EEMBuildGate` as a command: the player's gate over the pieces on the line, and none
    /// where five pieces do not stand.
    #[test]
    fn the_build_gate_command_builds_over_the_pieces() {
        with_gate(|world| {
            for x in 4..9u8 {
                world.spawn(1, WALL, f32::from(x) + 0.5, 5.5, None).unwrap();
            }
            let order = |world: &mut World<'_>, tile, orientation| {
                let action =
                    crate::command::Action::BuildGate { tech: GATE_TECH, tile, orientation };
                let tick = world.tick();
                let command = crate::command::Command { tick, player: 1, sequence: 0, action };
                world.submit(command).unwrap();
                world.step();
            };
            order(world, (6, 6), 1);
            assert!(world.units().iter().all(|u| u.class != GATE), "no pieces there");
            order(world, (6, 5), 1);
            let parts = world.units().iter().filter(|u| u.alive && u.class == GATE).count();
            assert_eq!(parts, GATE_PARTS, "five parts");
        });
    }

    /// A person's gate placement (`FUN_0060331e`, `FUN_00603069`): on a straight wall of five
    /// the middle piece is marked at the start with the one orientation that fits it, along x,
    /// and a click there finds it; an end piece, bare ground and a wall laid after the start
    /// find none, and another player's wall is not marked. The tech's first producer is the
    /// wall marked, and `CanBuildTech` passes for an available tech paid for.
    #[test]
    fn a_person_places_a_gate_on_the_middle_of_a_wall() {
        with_gate(|world| {
            for x in 4..9u8 {
                world.spawn(1, WALL, f32::from(x) + 0.5, 5.5, None).unwrap();
            }
            let mut marks = [GateMark::default(); 8];
            let count = world.mark_gate_pieces(1, WALL, &mut marks);
            assert_eq!(count, 1, "the middle piece alone");
            let marks = &marks[..count];
            assert_eq!(world.gate_mark_at((6, 5), marks), Some(1), "the middle, along x");
            assert_eq!(world.gate_mark_at((4, 5), marks), None, "an end piece");
            assert_eq!(world.gate_mark_at((6, 7), marks), None, "bare ground");
            let mut theirs = [GateMark::default(); 8];
            assert_eq!(world.mark_gate_pieces(2, WALL, &mut theirs), 0, "another's wall");
            // A piece laid after the start is not marked: the marks hold for the placement.
            for x in 4..9u8 {
                world.spawn(1, WALL, f32::from(x) + 0.5, 8.5, None).unwrap();
            }
            assert_eq!(world.gate_mark_at((6, 8), marks), None, "laid after the start");
            // The gate's tech names its producer as the wall it marks; the fixture's, a citizen.
            assert_eq!(world.gate_wall(GATE_TECH), Some(2), "the first producer");
            assert_eq!(world.gate_wall(1), None, "no such tech");
            world.players[1].stockpile = [0; crate::world::STOCKPILE_SLOTS];
            assert!(!world.may_send_gate(1, GATE_TECH), "its 10 wood unpaid");
            world.players[1].stockpile[3] = 10;
            assert!(world.may_send_gate(1, GATE_TECH), "available and paid for");
            assert!(!world.may_send_gate(1, 1), "no such tech");
        });
    }

    /// The ground test (`FUN_006036c7`): a corner raised less than 0.4 above its tile's lowest
    /// does not count as raised (`CountRaisedCorners`), one raised 0.4 does, alone; two raised
    /// along one side are allowed; and a spread of exactly 0.6 fits while 0.7 does not. Checked
    /// on the line along x centred on (6, 5), each case from flat ground.
    #[test]
    fn the_ground_test_counts_corners_raised_by_four_tenths() {
        with_gate(|world| {
            for x in 4..9u8 {
                world.spawn(1, WALL, f32::from(x) + 0.5, 5.5, None).unwrap();
            }
            let row = world.map().side() + 1;
            // The line's near edge, every tile's two corners at y 5.
            let edge = [(4, 5), (5, 5), (6, 5), (7, 5), (8, 5), (9, 5)];
            let fits = |world: &mut World<'_>, corners: &[(u32, u32)], height: f32| {
                for &(x, y) in corners {
                    assert!(world.map_mut().restore_height(y * row + x, height));
                }
                let fits = world.gate_fits(2, 1);
                for &(x, y) in corners {
                    assert!(world.map_mut().restore_height(y * row + x, 0.0));
                }
                fits
            };
            assert!(fits(world, &[], 0.0), "flat ground");
            assert!(fits(world, &[(6, 5)], 0.3), "under 0.4 is not raised");
            assert!(!fits(world, &[(6, 5)], 0.4), "one raised corner");
            assert!(fits(world, &edge, 0.6), "a raised side, 0.6 at most");
            assert!(!fits(world, &edge, 0.7), "too steep");
        });
    }

    /// A gate built by command joins the active list as the original's does: its parts have
    /// no id until the tick's end, when their owner adds them and asks for their activation
    /// (`RTSPlayer::AddPendingUnits` 0055f8bb, `EEPlayer::AddUnit` 005549d1), so none is
    /// updated in the command's own tick, and the head joins at the back at the next tick's
    /// start. The doors and posts, linked by then (`+0x1cc`), never join, nor does the start's
    /// rebuild list them. Checked on the list after each of the two ticks and a rebuild.
    #[test]
    fn a_commanded_gates_head_alone_joins_after_its_tick() {
        with_gate(|world| {
            for x in 4..9u8 {
                world.spawn(1, WALL, f32::from(x) + 0.5, 5.5, None).unwrap();
            }
            world.spawn(2, 1, 2.5, 7.5, None).unwrap();
            world.step();
            let action =
                crate::command::Action::BuildGate { tech: GATE_TECH, tile: (6, 5), orientation: 1 };
            let tick = world.tick();
            let command = crate::command::Command { tick, player: 1, sequence: 0, action };
            world.submit(command).unwrap();
            world.step();
            let first = world.units().iter().position(|u| u.class == GATE).unwrap();
            let parts: [u32; GATE_PARTS] = core::array::from_fn(|p| world.units()[first + p].id);
            assert!(parts.windows(2).all(|w| w[1] == w[0] + 1), "built in part order");
            let listed = |world: &World<'_>, id: u32| {
                world.active_units().any(|i| world.units()[crate::map::index(i)].id == id)
            };
            assert!(parts.iter().all(|p| !listed(world, *p)), "not in the command's tick");
            assert!(world.added.count == 0 && !world.added.ticking, "added at the tick's end");
            world.step();
            let only_head = |world: &World<'_>| parts.map(|p| listed(world, p));
            assert_eq!(only_head(world), [false, false, true, false, false], "the head alone");
            let back = world.active_units().next().map(|i| world.units()[crate::map::index(i)].id);
            assert_eq!(back, Some(parts[2]), "at the back");
            world.order_start_list();
            world.step();
            assert_eq!(only_head(world), [false, false, true, false, false], "after a rebuild");
        });
    }

    /// The parts die with the head (`EEComplexUnit::Kill` 005ed43f calls the next unit's `Kill`
    /// with its own flag, 005ed61d): all five are bodies in Dying at once, with no hit points,
    /// nothing refuses passage any more, and the gate counts as one building lost. Only the
    /// head is on the active list, so it alone has turns: it sinks, and sinks the two posts
    /// with itself (`UpdateCollapse` 0054bf34), two draws each, six a tick; the doors stand
    /// where they were. Then it rots, its timer written over theirs (00624df8), and the five
    /// are deleted together (0061ad41).
    #[test]
    fn the_parts_die_with_the_head_and_sink_with_it() {
        use crate::death::{BODY, DYING};
        with_gate(|world| {
            let parts = gate_at(world, 1, (6, 5));
            world.step();
            let lost = |world: &World<'_>| {
                world.player(1).unwrap().statistics.last(crate::statistics::BUILDINGS_LOST)
            };
            let (before, post) = (lost(world), world.index_of(parts[0]).unwrap());
            world.wound(post, 1_000_000, 0);
            for part in parts {
                let body = world.unit(part).unwrap();
                assert_eq!((body.alive, body.hit_points), (false, 0), "dead with the head");
                assert_eq!((body.corpse, body.action), (BODY, DYING), "a body of its own");
            }
            assert!(world.gate_lets_through(None, (4, 5)), "a fallen post stops nobody");
            assert_eq!(lost(world), before + 1, "one building lost");
            let height = |world: &World<'_>, part: u32| world.unit(part).unwrap().z;
            let start = height(world, parts[2]);
            let mut drawn = world.random_state();
            world.step();
            let draws = (0..40).position(|_| {
                let reached = world.random_state() == drawn;
                drawn = after_one_draw(drawn);
                reached
            });
            assert_eq!(draws, Some(2 + 6), "two a tick, two for the head and two a post");
            let fall = start - height(world, parts[2]);
            assert!((fall - 0.0065).abs() < 1e-5, "a tick's sinking: {fall}");
            assert!((start - height(world, parts[1])).abs() < 1e-5, "a door stands");
            assert!((start - height(world, parts[4]) - fall).abs() < 1e-5, "a post the same");
            let mut head_gone = 0u32;
            for tick in 1..1000u32 {
                world.step();
                let gone = |part: usize| world.unit(parts[part]).is_none_or(|u| u.deleted);
                assert!([0, 1, 3, 4].map(gone) == [gone(2); 4], "the five together");
                if gone(2) {
                    head_gone = tick;
                    break;
                }
            }
            assert!((300..=330).contains(&head_gone), "once it has sunk: {head_gone}");
        });
    }

    /// The synchronized generator's state after one draw from `state`.
    fn after_one_draw(state: u32) -> u32 {
        let mut random = rts_engine::random::Random::with_state(state);
        random.generate();
        random.state()
    }

    /// Damage to any part goes to the head, and when it falls every part falls with it. A head
    /// killed without its animation (Dead at once) leaves no body, nor do its parts, and all
    /// are deleted at the end of the tick. A part killed itself takes only those after it.
    #[test]
    fn damage_goes_to_the_head_and_the_parts_die_with_it() {
        use crate::units::Killed;
        with_gate(|world| {
            let parts = gate_at(world, 1, (6, 5));
            let post = world.index_of(parts[0]).unwrap();
            let before = world.unit(parts[0]).unwrap().hit_points;
            let head_before = world.unit(parts[2]).unwrap().hit_points;
            world.wound(post, 30, 0);
            assert_eq!(world.unit(parts[0]).unwrap().hit_points, before, "the post keeps its own");
            assert_eq!(world.unit(parts[2]).unwrap().hit_points, head_before - 30, "the head");
            let door = world.index_of(parts[3]).unwrap();
            world.remove(door);
            let alive: [bool; 5] = core::array::from_fn(|p| world.unit(parts[p]).unwrap().alive);
            assert_eq!(alive, [false, true, true, false, false], "part 3 and those after it");
            let parts = gate_at(world, 1, (6, 8));
            let head = world.index_of(parts[2]).unwrap();
            world.remove_as(head, Killed::Gone);
            assert!(parts.iter().all(|p| !world.unit(*p).unwrap().alive), "the whole falls");
            assert!(parts.iter().all(|p| world.unit(*p).unwrap().corpse == 0), "no bodies");
            world.step();
            assert!(parts.iter().all(|p| world.unit(*p).is_none_or(|u| u.deleted)), "deleted");
        });
    }

    /// A gate's passage (`RefusesPassage_005ec317`): the posts refuse everyone; a closed door
    /// lets its owner's unit through but not an enemy's, nor its owner's once locked; an open
    /// door lets anyone through.
    #[test]
    fn closed_doors_let_friends_through_and_posts_nobody() {
        with_gate(|world| {
            world.set_war(1, 2, true);
            world.set_war(2, 1, true);
            let parts = gate_at(world, 1, (6, 5));
            world.count_blockers();
            let friend = world.spawn(1, 1, 6.5, 7.5, None).unwrap();
            let enemy = world.spawn(2, 1, 6.5, 3.5, None).unwrap();
            let (friend, enemy) = (*world.unit(friend).unwrap(), *world.unit(enemy).unwrap());
            let lets =
                |world: &World<'_>, mover: &Unit, x| world.gate_lets_through(Some(mover), (x, 5));
            assert!(!lets(world, &friend, 4) && !lets(world, &friend, 8), "posts refuse");
            assert!(lets(world, &friend, 6) && lets(world, &friend, 5), "a friend passes a door");
            assert!(!lets(world, &enemy, 6), "an enemy does not");
            assert!(!world.gate_lets_through(None, (6, 5)), "nor does nobody");
            let part = |at: usize| *world.unit(parts[at]).unwrap();
            assert!(world.lets_pass(&part(2), &friend) && !world.lets_pass(&part(2), &enemy));
            assert!(!world.lets_pass(&part(0), &friend), "a post refuses its owner's too");
            let head = world.index_of(parts[2]).unwrap();
            world.order_lock(1, parts[2], true);
            assert!(world.unit(parts[1]).unwrap().locked && world.unit(parts[3]).unwrap().locked);
            assert!(!lets(world, &friend, 6) && !lets(world, &friend, 7), "locked");
            world.unit_mut(head).action = gate::OPEN;
            assert!(lets(world, &enemy, 6), "an open door lets anyone through");
            assert!(!lets(world, &enemy, 7), "the door beside it keeps its own Closed");
            assert!(lets(world, &enemy, 6) && lets(world, &enemy, 2), "a tile with no gate");
        });
    }

    /// The part a unit is sent to (`PickGateChainPart_006311a8`): with the gate closed, the
    /// first part after the head whatever its distance, then any nearer (never the head); with
    /// it open, the nearer post, the doors being open.
    #[test]
    fn the_part_picked_is_a_post_when_the_gate_stands_open() {
        with_gate(|world| {
            let parts = gate_at(world, 1, (6, 5));
            let near_left = world.spawn(2, 1, 3.5, 6.5, None).unwrap();
            let near_head = world.spawn(2, 1, 6.5, 6.5, None).unwrap();
            let slot = |world: &World<'_>, id| world.index_of(id).unwrap();
            let head = slot(world, parts[2]);
            let picked = |world: &World<'_>, from| {
                world.pick_gate_part(slot(world, from), head).map(|i| world.units()[i as usize].id)
            };
            assert_eq!(picked(world, near_left), Some(parts[0]), "closed: the nearest after it");
            assert_eq!(picked(world, near_head), Some(parts[1]), "the first, not the head");
            world.unit_mut(head).action = gate::OPEN;
            assert!(world.open_door(slot(world, parts[3])), "a door of an open gate");
            assert!(!world.open_door(slot(world, parts[4])), "a post never is");
            assert_eq!(picked(world, near_left), Some(parts[0]));
            assert_eq!(picked(world, near_head), Some(parts[0]), "the first post found");
        });
    }

    /// A gate is seen by whichever part is (`IsUnitVisibleToPlayer_00631b64` asks every tile
    /// `ListFootprintTiles_00635629` lists, for a gate its whole chain's): its far post in sight
    /// shows the near post and the doors too.
    #[test]
    fn a_gate_is_seen_by_any_of_its_parts() {
        with_gate(|world| {
            let parts = gate_at(world, 1, (6, 5));
            let seen = |world: &World<'_>, id: u32| {
                let unit = *world.unit(id).unwrap();
                crate::triggers::conditions::visible_to(world, &unit, 2, false)
            };
            for tile in 4..=8 {
                assert_eq!(world.map().visibility(2, tile, 5), 0, "dark");
            }
            assert!(parts.iter().all(|part| !seen(world, *part)), "unseen");
            world.map.stamp_tile(2, 8, 5, true);
            assert!(world.map().visibility(2, 8, 5) >= 2, "the far post's tile in sight");
            assert!(world.map().visibility(2, 4, 5) < 2, "the near post's not");
            assert!(parts.iter().all(|part| seen(world, *part)), "every part seen");
        });
    }

    /// An attack on a gate's head is made on the part the attacker is sent to, at once
    /// (0060ad45, through `PickGateChainPart_006311a8`), while a computer's counts on the head
    /// given; one on another part stays there, and a priest's stays on the head.
    #[test]
    fn an_attack_on_a_gates_head_is_made_on_its_nearest_part() {
        with_gate(|world| {
            world.set_war(1, 2, true);
            world.set_war(2, 1, true);
            let parts = gate_at(world, 1, (6, 5));
            let attacker = world.spawn(2, 1, 3.5, 7.5, None).unwrap();
            let at = world.index_of(attacker).unwrap();
            crate::crowding::tests::played_by_computer(world, 2);
            let aim = |id: u32, tile: (u16, u16)| crate::behavior::Goal {
                target: crate::behavior::Target::Unit { id, tile },
                player: true,
                attempts: 0,
            };
            assert!(world.give_order(at, aim(parts[2], (6, 5)), false));
            assert_eq!(world.units()[at as usize].goal, aim(parts[0], (4, 5)), "the near post");
            let crowding = |world: &World<'_>, id: u32| world.unit(id).unwrap().crowding;
            assert_eq!((crowding(world, parts[2]), crowding(world, parts[0])), (1, 0));
            assert!(world.give_order(at, aim(parts[4], (8, 5)), false));
            assert_eq!(world.units()[at as usize].goal, aim(parts[4], (8, 5)), "as given");
            let classes = world.rules.classes.len();
            world.stats[2 * classes + 1].unit_class = 13;
            assert!(world.give_order(at, aim(parts[2], (6, 5)), false));
            assert_eq!(world.units()[at as usize].goal, aim(parts[2], (6, 5)), "a priest's");
        });
    }

    /// An attacker whose target is an open gate's door is sent to a post
    /// (TargetIsSpecialEnemy, ChangeTargetForSpecialEnemy); a citizen repairing a gate repairs
    /// its head, and when that door is open is sent to a post (RepairIsSpecialUnit,
    /// ChangeTargetForSpecialRepair), which no longer counts as special.
    #[test]
    fn attackers_and_repairers_leave_an_open_door_for_a_post() {
        with_gate(|world| {
            world.set_war(1, 2, true);
            world.set_war(2, 1, true);
            let parts = gate_at(world, 1, (6, 5));
            let head = world.index_of(parts[2]).unwrap();
            world.unit_mut(head).action = gate::OPEN;
            let attacker = world.spawn(2, 1, 3.5, 7.5, None).unwrap();
            let at = world.index_of(attacker).unwrap();
            world.unit_mut(at).goal.target =
                crate::behavior::Target::Unit { id: parts[3], tile: (7, 5) };
            let unit = world.units()[at as usize];
            assert!(world.target_is_open_gate(&unit), "the door of an open gate");
            world.retarget_gate(at);
            let unit = world.units()[at as usize];
            assert_eq!(
                unit.goal.target,
                crate::behavior::Target::Unit { id: parts[0], tile: (4, 5) }
            );
            assert!(!world.target_is_open_gate(&unit), "a post is not special");
            let citizen = world.spawn(1, 2, 9.5, 6.5, None).unwrap();
            let c = world.index_of(citizen).unwrap();
            let target = world.build_target(parts[4]);
            assert_eq!(target, world.build_target(parts[2]));
            assert!(matches!(target, crate::behavior::Target::Build { repair: true, .. }));
            world.unit_mut(c).goal.target = target;
            let unit = world.units()[c as usize];
            assert!(world.repair_is_open_gate(&unit), "the head is open");
            world.retarget_repair(c);
            let unit = world.units()[c as usize];
            // The part is the site; the goal keeps the class of the head it was made on.
            let crate::behavior::Target::Build { class, .. } = target else { unreachable!() };
            assert!(matches!(
                unit.goal.target,
                crate::behavior::Target::Build { site, class: kept, .. }
                    if site == parts[4] && kept == class
            ));
            assert!(!world.repair_is_open_gate(&unit), "no loop between the two");
            let _ = gate_fixture;
        });
    }
}
