//! Contact lists and the order of objects on a tile (`notes/movement.md` 3.2.1), so that soft
//! collision (`crate::collision`) meets a unit's neighbours, and sums their pushes, in the
//! original's order.
//!
//! **Tiles.** The original keeps, on each tile, a list of the objects standing on it
//! (`notes/world.md` 3.3.1): `EEUnit::SetTile` (00616f9d) takes a unit off its old tiles and
//! prepends it to its new ones whenever its tile changes, so a tile lists its objects newest
//! first. The port does not keep the lists themselves: it gives a unit a stamp, [`Unit::listed`],
//! each time it is listed ([`World::listings`] counts them), and a tile's list is then its
//! units by descending stamp. Buildings, resources and ambient objects are listed on their
//! whole footprint, other units on the tile they stand on ([`footprint`]).
//!
//! **Contacts.** Each unit with collisions on keeps a list of the units in contact with it
//! (`u+0xc4`). When it changes tile (`MoveToPoint_005f0252`, `MoveToVector_005f033a`,
//! `CommitTransformation_005f043b`), it first leaves its contacts' lists and empties its own
//! (`ClearContacts_005e960d`), then scans the tiles round it, x outer and y inner, each tile's
//! objects in list order, and every colliding unit it finds goes to the front of both lists
//! (`FindContacts_005e8f0e`, `AddContact_005e8b77`, no duplicates). Its death empties the lists
//! too (`EEComplexUnit::Kill` 005ed43f). So the lists are symmetric, and a unit's list holds the
//! newest contact first: that is the order `ResolveContacts` (005498c4) walks.
//!
//! The scan asks hit points of the units it finds and not of the one scanning, so a crashing
//! helicopter, the one body that still changes tile, joins the lists of the helicopters near it
//! until its next tile or its removal. They give it no push (0054d32a asks its hit points), but
//! a contact is enough to open their collision step, which spends a push they still hold.
//!
//! The lists live in a pool of nodes the caller lends ([`nodes`] for a table of units): the
//! first node of each slot heads its list, the rest are free. They are saved and hashed; the
//! stamps are saved, the tiles derived ([`crate::lookup::Hot::tile`]).

use crate::units::Unit;
use crate::world::World;

/// The end of a list, and no tile.
pub(crate) const END: u32 = u32::MAX;
/// Free nodes the pool holds per unit slot, beyond the slot's head: half that many contacts a
/// unit on average, as each contact takes a node in both lists.
pub const CONTACTS_PER_SLOT: usize = 8;
/// The unit classes listed on their whole footprint (`notes/world.md` 3.3.1): ambient (0),
/// resources (1), and the buildings (2, 19, the naval building 21, 24, the gate 25, the
/// fortress 29), whose class slots 33 and 37 list the footprint.
const FOOTPRINTED: [i32; 8] = [0, 1, 2, 19, 21, 24, 25, 29];
/// The resources' unit class (`EEUCResource`), whose listing skips a unit queued for delete.
const RESOURCE_CLASS: i32 = 1;
/// The widest footprint a class may have (`crate::units::footprint_corner`).
const FOOTPRINT_MAX: u32 = 16;

/// Marks a projectile's stamp, while a loaded game is listed again, as "just before the unit in
/// this slot" ([`World::relist_loaded_units`]); no count of listings comes near it.
const NEXT: u32 = 1 << 31;

const _: () = assert!(crate::units::UNIT_COUNT_MAX < NEXT, "a slot fits under the mark");
const _: () = assert!(CONTACTS_PER_SLOT >= 2, "room for a contact in both lists");
const _: () = assert!(FOOTPRINT_MAX <= u8::MAX as u32, "a footprint fits a byte");

/// The contact lists a world keeps: the pool of nodes (a head per unit slot, then the free
/// ones chained from `free`), the last listing stamp given (`Unit::listed`, saved), the widest
/// footprint of a colliding class listed on it, and the widest of any class.
#[derive(Debug)]
pub(crate) struct Pool<'a> {
    pub(crate) nodes: &'a mut [Node],
    pub(crate) free: u32,
    pub(crate) listings: u32,
    /// The last region stamp given (`Unit::regioned`, `crate::regions`; saved).
    pub(crate) regions: u32,
    pub(crate) footprint_max: u32,
    pub(crate) footprint_any_max: u32,
}

impl Pool<'_> {
    /// What decides later play (`crate::world::fields`): the stamps given and the widest
    /// footprints. Each unit's list is compared with it
    /// (`World::contacts_of`); which free node the next contact takes shows nowhere.
    pub(crate) fn decides(&self) -> impl core::fmt::Debug + PartialEq + '_ {
        let Pool { nodes, free, listings, regions, footprint_max, footprint_any_max } = self;
        assert!(*free == END || crate::map::index(*free) < nodes.len(), "a node of the pool");
        assert!(footprint_max <= footprint_any_max, "the colliding classes are among all");
        (listings, regions, footprint_max, footprint_any_max)
    }
}

/// A node of a contact list: the contact's slot and the next node.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Node {
    pub(crate) unit: u32,
    pub(crate) next: u32,
}

impl Default for Node {
    fn default() -> Node {
        Node { unit: END, next: END }
    }
}

/// The nodes a pool for `slots` unit slots holds: a head per slot and its share of free nodes.
pub const fn nodes(slots: usize) -> usize {
    let count = slots * (1 + CONTACTS_PER_SLOT);
    assert!(count >= slots, "a head per slot at least");
    assert!(slots == 0 || count > slots, "and some free nodes");
    count
}

/// Links every node past the heads into the free list and empties every head; returns the
/// free list's first node.
pub(crate) fn clear(pool: &mut [Node], slots: usize) -> u32 {
    assert!(pool.len() >= slots, "a head per slot");
    assert!(u32::try_from(pool.len()).is_ok_and(|n| n < END), "nodes numbered below the end");
    pool.fill(Node::default());
    let length = pool.len();
    for (at, node) in pool.iter_mut().enumerate().skip(slots) {
        node.next = if at + 1 < length { u32::try_from(at + 1).expect("checked") } else { END };
    }
    if slots < length { u32::try_from(slots).expect("checked") } else { END }
}

/// The side of the square of tiles a unit of class `unit_class` and `tile_size` is listed on.
pub(crate) fn footprint(unit_class: i32, tile_size: u32) -> u8 {
    let side =
        if FOOTPRINTED.contains(&unit_class) { tile_size.clamp(1, FOOTPRINT_MAX) } else { 1 };
    u8::try_from(side).expect("bounded")
}

/// The tiles from `floor(at − reach)` to `floor(at + reach)` along one axis, as
/// `FindContacts_005e8f0e` floors them.
#[allow(clippy::cast_possible_truncation, reason = "positions on a map under 512 tiles")]
fn span(at: f32, reach: f32) -> (i32, i32) {
    assert!(at.is_finite() && reach >= 0.5, "a position and a colliding unit's reach");
    let floor = |v: f32| {
        let t = v as i32;
        if (t as f32) > v { t - 1 } else { t }
    };
    let span = (floor(at - reach), floor(at + reach));
    assert!(span.0 <= span.1, "low before high");
    span
}

impl World<'_> {
    /// Where `unit` comes in a frame's walk of the map (`BuildObjectRenderQueues_00503b83`: the
    /// visible tile rows from the lowest `y`, each row's tiles from the lowest `x`, each tile's
    /// objects in list order, newest listed first, a unit filed at the first tile that lists
    /// it): the number `y × 512 + x` of the tile it is anchored on, its footprint's low corner,
    /// and its listing stamp, which sorts newest first when descending. None for a unit on no
    /// tile (held, deleted, off the map).
    pub fn tile_listing(&self, unit: &Unit) -> Option<(u32, u32)> {
        let class = self.class(unit.class)?;
        let side = footprint(class.unit_class, class.tile_size);
        let tile = anchor(unit, side, self.map().side());
        assert!(tile == END || tile < 512 * 512, "a tile of the largest map");
        assert!(tile == END || !unit.held, "a held unit is on no tile");
        (tile != END).then_some((tile, unit.listed))
    }
}

impl World<'_> {
    /// The head of slot `index`'s contact list.
    fn head(&self, index: u32) -> u32 {
        self.contacts.nodes[crate::map::index(index)].next
    }

    /// The slots in contact with unit `index`, newest first, written to `out`; returns how many.
    /// The game stops when `out` is too short.
    pub(crate) fn contacts_of(&self, index: u32, out: &mut [u32]) -> usize {
        let mut at = self.head(index);
        let mut count = 0;
        for _ in 0..self.contacts.nodes.len() {
            if at == END {
                break;
            }
            let node = self.contacts.nodes[crate::map::index(at)];
            crate::room::push("contacts of a unit", out, &mut count, node.unit);
            at = node.next;
        }
        assert!(count <= out.len());
        assert!(out[..count].iter().all(|other| *other != index), "never itself");
        count
    }

    /// The slots in contact with unit `index`, newest first.
    pub(crate) fn contacts_listed(&self, index: u32) -> impl Iterator<Item = u32> + Clone + '_ {
        assert!(index < self.unit_count, "a slot of the table");
        let mut at = self.head(index);
        (0..self.contacts.nodes.len()).map_while(move |_| {
            let node = (at != END).then(|| self.contacts.nodes[crate::map::index(at)])?;
            at = node.next;
            assert_ne!(node.unit, index, "never itself");
            Some(node.unit)
        })
    }

    /// Whether `other` is in unit `index`'s list.
    fn in_contact(&self, index: u32, other: u32) -> bool {
        let mut at = self.head(index);
        for _ in 0..self.contacts.nodes.len() {
            if at == END {
                return false;
            }
            let node = self.contacts.nodes[crate::map::index(at)];
            if node.unit == other {
                return true;
            }
            at = node.next;
        }
        unreachable!("a list is no longer than the pool")
    }

    /// Puts `other` at the front of unit `index`'s list, from a node the caller checked free.
    fn push_contact(&mut self, index: u32, other: u32) {
        let node = self.contacts.free;
        assert_ne!(node, END, "the caller checked for a free node");
        let free = &mut self.contacts.nodes[crate::map::index(node)];
        self.contacts.free = free.next;
        let head = self.head(index);
        self.contacts.nodes[crate::map::index(node)] = Node { unit: other, next: head };
        self.contacts.nodes[crate::map::index(index)].next = node;
        assert_eq!(self.head(index), node, "at the front");
    }

    /// Appends `other` to the back of unit `index`'s list, as a load rebuilds it in its saved
    /// order; `tail` is the list's last node or its head. Returns the new last node, or `None`
    /// when the pool is spent.
    pub(crate) fn append_contact(&mut self, tail: u32, other: u32) -> Option<u32> {
        let node = self.contacts.free;
        if node == END {
            return None;
        }
        assert_eq!(self.contacts.nodes[crate::map::index(tail)].next, END, "the list's end");
        self.contacts.free = self.contacts.nodes[crate::map::index(node)].next;
        self.contacts.nodes[crate::map::index(node)] = Node { unit: other, next: END };
        self.contacts.nodes[crate::map::index(tail)].next = node;
        assert_ne!(node, tail, "a fresh node");
        Some(node)
    }

    /// Takes `other` out of unit `index`'s list, if there (`RemoveContact_005ef0ad`).
    fn remove_contact(&mut self, index: u32, other: u32) {
        assert_ne!(index, other, "a unit is never its own contact");
        let mut before = index;
        for _ in 0..self.contacts.nodes.len() {
            let at = self.contacts.nodes[crate::map::index(before)].next;
            if at == END {
                return;
            }
            let node = self.contacts.nodes[crate::map::index(at)];
            if node.unit == other {
                self.contacts.nodes[crate::map::index(before)].next = node.next;
                self.contacts.nodes[crate::map::index(at)] =
                    Node { unit: END, next: self.contacts.free };
                self.contacts.free = at;
                return;
            }
            before = at;
        }
        unreachable!("a list is no longer than the pool")
    }

    /// Unit `index` leaves every contact's list and empties its own (`ClearContacts_005e960d`).
    pub(crate) fn clear_contacts(&mut self, index: u32) {
        let mut at = self.head(index);
        for _ in 0..self.contacts.nodes.len() {
            if at == END {
                break;
            }
            let node = self.contacts.nodes[crate::map::index(at)];
            self.remove_contact(node.unit, index);
            self.contacts.nodes[crate::map::index(at)] =
                Node { unit: END, next: self.contacts.free };
            self.contacts.free = at;
            at = node.next;
        }
        self.contacts.nodes[crate::map::index(index)].next = END;
        assert_eq!(self.head(index), END, "an empty list");
    }

    /// Unit `index` was just listed on a tile, or taken off the map: a fresh stamp for its place
    /// on its tiles' lists, then, with collisions on, its contacts found again (the tile change
    /// in `MoveToPoint_005f0252` and its siblings). A unit off the map finds none, nor a body other
    /// than a crashing helicopter's, the only one that moves of itself.
    ///
    /// A resource queued for delete is taken off its old tiles but not put on the new ones
    /// (`EEUCResource::AddToTileLists` 006081eb returns at once when `+0x28` is set; its
    /// removal, 006082d4, walks the footprint as the ambient objects' does): the port's
    /// deleted resource keeps no stamp, as one off the map keeps none.
    pub(crate) fn relist(&mut self, index: u32, colliding_before: bool) {
        let hot = self.hot[crate::map::index(index)];
        let unit = &self.units[crate::map::index(index)];
        let skipped = unit.deleted && self.class_of(unit).unit_class == RESOURCE_CLASS;
        if hot.tile == END || skipped {
            self.units[crate::map::index(index)].listed = 0;
        } else {
            self.contacts.listings += 1;
            self.units[crate::map::index(index)].listed = self.contacts.listings;
        }
        assert!(!skipped || self.units[crate::map::index(index)].listed == 0, "unlisted");
        if colliding_before || hot.radius > 0.0 {
            self.clear_contacts(index);
        }
        let unit = &self.units[crate::map::index(index)];
        let scans = unit.alive || unit.crashing();
        if hot.radius > 0.0 && hot.tile != END && scans {
            // Airplanes and air animals crash too, but keep no collisions.
            assert!(unit.alive || (hot.layer & 4) != 0, "of the bodies, only a helicopter's");
            self.find_contacts(index);
        }
        assert!(
            hot.tile == END
                || skipped
                || self.units[crate::map::index(index)].listed == self.contacts.listings
        );
        assert!(hot.tile != END || self.head(index) == END, "off the map, no contacts");
    }

    /// Lists every unit of a loaded file on its tiles and finds its contacts among those listed
    /// before it, in the order the file made them, once their records are back
    /// (`EEWorld::RelistUnitsAfterRestore_005313d6`). As each was placed a site had not yet its
    /// begun word (`+0x345`), so whoever stood beside it had no contact with it.
    ///
    /// The patrol points made as the file loaded, by the players' `Update` (0055a48b) after every
    /// unit, are listed after them all in the same walk: each is newer on its tile than the units
    /// there, and hides a wall from the pass that finds its junctions (0062e7c1).
    pub(crate) fn relist_loaded_units(&mut self) {
        let before = self.contacts.listings;
        // The projectiles' records stand among the units' in the file, and each was stamped as it
        // was placed; so the walk lists each just before the first unit placed after it.
        let projectiles = self.shot_count + self.remains().len();
        for index in 0..self.unit_count {
            let placed = self.units[crate::map::index(index)].listed;
            self.units[crate::map::index(index)].listed = 0;
            if placed != 0 && projectiles > 0 {
                self.projectiles_before(placed, NEXT | index);
            }
            self.clear_contacts(index);
        }
        // The rest stand after every unit.
        self.projectiles_before(NEXT, NEXT | self.unit_count);
        for index in 0..self.unit_count {
            if projectiles > 0 {
                self.relist_projectiles(NEXT | index);
            }
            self.relist(index, false);
        }
        self.relist_projectiles(NEXT | self.unit_count);
        self.patrols.list_all(self.contacts.listings);
        assert!(self.contacts.listings >= before, "newer stamps");
        let most = self.unit_count + u32::try_from(projectiles).expect("a bounded sky");
        assert!(self.contacts.listings - before <= most, "one a unit on the map");
    }

    /// The `at`th projectile, in flight then lying, came onto its tile at `stamp`, as a save of
    /// the port's has it; one with no place keeps none.
    pub(crate) fn set_projectile_stamp(&mut self, at: usize, stamp: u32) {
        assert!(stamp != 0, "a stamp");
        let place = self.projectile_place_of(at).expect("a projectile of the save");
        if place != 0 {
            self.unit_list.set_place_stamp(crate::unit_list::slot_of(place), stamp);
        }
        assert!(place == 0 || self.unit_list.stamp(place) == stamp, "kept");
    }

    /// The place on the world's list of the `at`th projectile, in flight then lying.
    fn projectile_place_of(&self, at: usize) -> Option<u16> {
        let shots = self.shots();
        let remains = self.remains();
        assert!(shots.len() + remains.len() < u16::MAX as usize, "a bounded sky");
        let place = match shots.get(at) {
            Some(shot) => Some(shot.list_place),
            None => remains.get(at - shots.len()).map(|left| left.list_place),
        };
        assert_eq!(place.is_some(), at < shots.len() + remains.len(), "one for each");
        place
    }

    /// Every projectile stamped before `placed` and not marked yet takes `mark`.
    fn projectiles_before(&mut self, placed: u32, mark: u32) {
        assert!(placed <= NEXT && mark >= NEXT, "a stamp and a mark");
        let count = self.shot_count + self.remains().len();
        for at in 0..count {
            let place = self.projectile_place_of(at).expect("one of them");
            if self.unit_list.stamp(place) < placed {
                self.unit_list.set_place_stamp(crate::unit_list::slot_of(place), mark);
            }
        }
        assert!(count <= crate::shots::SHOTS_MAX + crate::remains::REMAINS_MAX, "a bounded sky");
    }

    /// The projectiles marked `mark` are listed on their tiles now.
    fn relist_projectiles(&mut self, mark: u32) {
        assert!(mark >= NEXT, "a mark");
        let count = self.shot_count + self.remains().len();
        for at in 0..count {
            let place = self.projectile_place_of(at).expect("one of them");
            if place != 0 && self.unit_list.stamp(place) == mark {
                self.stamp_projectile(place);
            }
        }
        assert!(self.contacts.listings < NEXT, "a count of listings");
    }

    /// Unit `index`'s contacts found anew (`FindContacts_005e8f0e`), its list empty: the
    /// colliding units listed on the tiles round it, met tile by tile (x outer, y inner) and on
    /// each tile newest first; each goes to the front of both lists.
    fn find_contacts(&mut self, index: u32) {
        assert_eq!(self.head(index), END, "found into an empty list");
        let own = self.hot[crate::map::index(index)];
        let ((x0, x1), (y0, y1)) = (span(own.x, own.reach), span(own.y, own.reach));
        let side = i32::try_from(self.map.side()).expect("a small map");
        // A footprint reaches half its side and a tile past its centre.
        #[allow(clippy::cast_precision_loss, reason = "a small footprint")]
        let wide = self.contacts.footprint_max as f32 * 0.5 + 0.5;
        #[allow(clippy::cast_precision_loss, reason = "tiles under 512")]
        let rectangle = (
            (x0 as f32 - wide, y0 as f32 - wide),
            ((x1 + 1) as f32 + wide, (y1 + 1) as f32 + wide),
        );
        // The first tile of the square a unit is listed on, as the scan meets it.
        let first = move |theirs: &crate::lookup::Hot| -> Option<u32> {
            if theirs.tile == END {
                return None;
            }
            let (tx, ty) = ((theirs.tile % 512) as i32, (theirs.tile / 512) as i32);
            let last = i32::from(theirs.footprint) - 1;
            let meets = tx <= x1 && tx + last >= x0 && ty <= y1 && ty + last >= y0;
            // Off-map tiles of the square are skipped, as the scan skips them.
            let on_map = tx < side && ty < side;
            let (fx, fy) = (tx.max(x0), ty.max(y0));
            let at = (fx - x0) * (y1 - y0 + 1) + (fy - y0);
            (meets && on_map).then(|| u32::try_from(at).unwrap_or(END))
        };
        let keep = |at: u32, theirs: &crate::lookup::Hot| {
            at != index
                && theirs.radius > 0.0
                && theirs.layer == own.layer
                && first(theirs).is_some()
        };
        // A unit on no tile's list (made in this tick and not yet placed, `crate::unit_list`,
        // or a resource queued for delete) is not met.
        let units = &*self.units;
        let listed = |at: u32, theirs: &crate::lookup::Hot| {
            keep(at, theirs) && units[crate::map::index(at)].listed != 0
        };
        let mut found = [0u32; crate::lookup::NEAR_MAX];
        let near = self.near((rectangle, rectangle), &mut found, listed);
        let count = near.unwrap_or(0);
        if near.is_none() {
            self.find_contacts_everywhere(index, &keep, &first);
            return;
        }
        let units = &*self.units;
        let order = |at: &u32| {
            let theirs = &self.hot[crate::map::index(*at)];
            (first(theirs).unwrap_or(END), u32::MAX - units[crate::map::index(*at)].listed)
        };
        found[..count].sort_unstable_by_key(order);
        for other in found.into_iter().take(count) {
            self.contact(index, other);
        }
        assert!(count <= crate::lookup::NEAR_MAX, "the buffer bounds the scan");
    }

    /// [`World::find_contacts`] when the grid's query overflows: the whole table, scanned in
    /// the same order, a tile of the square at a time.
    fn find_contacts_everywhere(
        &mut self,
        index: u32,
        keep: &dyn Fn(u32, &crate::lookup::Hot) -> bool,
        first: &dyn Fn(&crate::lookup::Hot) -> Option<u32>,
    ) {
        // The next unit is the one with the least (tile, newest) key past the last one met.
        let mut last: Option<(u32, u32)> = None;
        for _ in 0..self.unit_count {
            let mut best: Option<((u32, u32), u32)> = None;
            for at in 0..self.unit_count {
                let theirs = &self.hot[crate::map::index(at)];
                if !keep(at, theirs) || self.units[crate::map::index(at)].listed == 0 {
                    continue;
                }
                let key = (
                    first(theirs).unwrap_or(END),
                    u32::MAX - self.units[crate::map::index(at)].listed,
                );
                if last.is_some_and(|l| key <= l) || best.is_some_and(|(b, _)| key >= b) {
                    continue;
                }
                best = Some((key, at));
            }
            let Some((key, at)) = best else { break };
            last = Some(key);
            self.contact(index, at);
        }
        assert!(self.unit_count > 0, "the scanner is a unit");
    }

    /// Unit `other`, met by `index`'s scan, joins both lists when it collides
    /// (`FindContacts_005e8f0e`'s tests: collisions on, hit points, not a foundation still to
    /// begin, the same layer) and neither holds the other; a pool without two free nodes stops the game.
    fn contact(&mut self, index: u32, other: u32) {
        assert!(crate::map::index(other) < self.units.len(), "a slot of the list");
        assert_ne!(index, other, "a unit is never its own contact");
        if !self.collides(&self.units[crate::map::index(other)]) || self.in_contact(index, other) {
            return;
        }
        let free = self.contacts.free;
        let second =
            if free == END { END } else { self.contacts.nodes[crate::map::index(free)].next };
        assert!(second != END, "two free nodes of the contact pool");
        if !self.in_contact(other, index) {
            self.push_contact(other, index);
        }
        self.push_contact(index, other);
        assert_eq!(self.contacts.nodes[crate::map::index(self.head(index))].unit, other);
    }

    /// The widest footprint of any class: how far from a tile the units listed on it stand.
    pub(crate) fn footprint_any_widest(classes: &[crate::classes::Class]) -> u32 {
        let most = classes
            .iter()
            .map(|class| u32::from(footprint(class.unit_class, class.tile_size)))
            .max()
            .unwrap_or(1);
        assert!((1..=FOOTPRINT_MAX).contains(&most), "a bounded footprint");
        assert!(most >= Self::footprint_widest(classes), "at least the colliding classes'");
        most
    }

    /// The largest footprint of a colliding class listed on its footprint, which bounds how far
    /// from a tile a unit listed on it may stand.
    pub(crate) fn footprint_widest(classes: &[crate::classes::Class]) -> u32 {
        let mut most = 1;
        for class in classes {
            let colliding = class.path_obstacle && class.inner_collision_sphere > 0.0;
            if colliding {
                most = most.max(u32::from(footprint(class.unit_class, class.tile_size)));
            }
        }
        assert!((1..=FOOTPRINT_MAX).contains(&most), "a bounded footprint");
        assert!(most >= 1, "every unit stands on a tile");
        most
    }
}

/// The tile `unit`, of footprint side `side`, is anchored on (its footprint's low corner, the
/// tile it stands on for a single tile) as a tile number, or [`END`] off the map.
pub(crate) fn anchor(unit: &Unit, side: u8, map_side: u32) -> u32 {
    // A deleted body is on no tile (`EEPlayer::DeleteQueuedUnits` 0055f947, `crate::units`).
    if unit.held || unit.deleted {
        return END;
    }
    // A flier off the map stands on the map's nearest tile (`crate::off_map`).
    if let Some((x, y)) = unit.off_map {
        return u32::from(y) * 512 + u32::from(x);
    }
    // One a file set down keeps the file's tile until it moves (`crate::units::KeptTile`).
    if !(unit.x >= 0.0 && unit.y >= 0.0) {
        return END;
    }
    let (x, y) = unit.kept_corner(u32::from(side));
    if x < map_side && y < map_side { y * 512 + x } else { END }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use std::vec::Vec;

    /// Colliding fighters: path obstacles of radius half a tile.
    fn colliding() -> crate::world::tests::Fixture {
        let mut fixture = crate::world::tests::Fixture::new();
        fixture.classes[1].maximum_velocity = 0.6;
        fixture.classes[1].path_obstacle = true;
        fixture.classes[1].inner_collision_sphere = 0.5;
        fixture
    }

    fn contacts(world: &crate::world::World<'_>, index: u32) -> Vec<u32> {
        let mut out = [0u32; 32];
        let count = world.contacts_of(index, &mut out);
        out[..count].to_vec()
    }

    /// A site joins contacts once its construction has begun, though it is not finished: a unit
    /// that changes tile beside it finds it again and stays pushed (`FindContacts_005e8f0e`
    /// asks unit slot 22, the waiting byte `+0x345`). In the capture Night908 an animal walking
    /// off a begun Barracks lost it at its next tile, and the game parted at tick 546.
    #[test]
    fn a_begun_site_stays_in_contact_past_a_tile_change() {
        let mut fixture = crate::world::tests::Fixture::sized(40);
        fixture.classes[1].path_obstacle = true;
        fixture.classes[1].inner_collision_sphere = 0.5;
        fixture.classes[4].unit_class = 2;
        fixture.classes[4].path_obstacle = true;
        fixture.classes[4].inner_collision_sphere = 1.0;
        let mut world = fixture.world(2);
        let site = world.spawn_foundation(1, 4, (20.0, 20.0)).expect("a site");
        let walker = world.spawn(1, 1, 24.5, 20.5, None).expect("a walker");
        world.place_queued_units();
        let (site, walker) = (world.index_of(site).unwrap(), world.index_of(walker).unwrap());
        assert!(contacts(&world, walker).is_empty(), "far from it");
        world.unit_mut(walker).x = 20.5;
        world.moved(walker);
        assert!(contacts(&world, walker).is_empty(), "a waiting site is not met");
        world.unit_mut(site).hit_points = 2;
        assert!(world.begin_site(site), "it begins");
        world.unit_mut(walker).y = 19.5;
        world.moved(walker);
        assert_eq!(contacts(&world, walker), [site], "a begun one is");
        assert_eq!(contacts(&world, site), [walker], "on both sides");
        assert!(world.units()[crate::map::index(site)].foundation, "still unfinished");
    }

    /// A unit laid dead as its saved game loads leaves the contacts it was placed among, as one
    /// that dies does: a ship beside a wreck used to push the wreck, which nothing may.
    #[test]
    fn a_loaded_body_is_in_nobodys_contacts() {
        let mut fixture = colliding();
        fixture.players = 3;
        let mut world = fixture.world(2);
        let body = world.spawn(1, 1, 8.5, 8.5, None).expect("a body to be");
        let beside = world.spawn(2, 1, 8.9, 8.5, None).expect("a neighbour");
        let (at, near) = (world.index_of(body).unwrap(), world.index_of(beside).unwrap());
        assert_eq!(contacts(&world, near), [at], "placed as the living are");
        world.lay_loaded_dead(body);
        assert!(contacts(&world, near).is_empty(), "no body in its contacts");
        assert!(contacts(&world, at).is_empty(), "nor any in the body's");
    }

    /// A loaded site gets its begun word only after the units are placed, so the walker beside
    /// it found no contact as it was placed; the relisting after the records are back finds it,
    /// on both sides, and leaves a site still to begin out. A citizen of a saved game beside an
    /// unfinished House walked off unpushed, where NeoEE's was pushed.
    #[test]
    fn a_loaded_begun_site_is_in_contact() {
        let mut fixture = colliding();
        fixture.players = 3;
        let mut world = fixture.world(2);
        let site = world.spawn(1, 1, 8.5, 8.5, None).expect("a site");
        let at = world.index_of(site).unwrap();
        world.unit_mut(at).foundation = true;
        let walker = world.spawn(1, 1, 8.9, 8.5, None).expect("a walker");
        let near = world.index_of(walker).unwrap();
        assert!(contacts(&world, near).is_empty(), "a site still to begin");
        world.relist_loaded_units();
        assert!(contacts(&world, near).is_empty(), "nor once relisted");
        world.unit_mut(at).begun = true;
        world.relist_loaded_units();
        assert_eq!(contacts(&world, near), [at], "begun");
        assert_eq!(contacts(&world, at), [near], "on both sides");
    }

    /// A unit placed among four others scans the tiles round it x outer and y inner, each
    /// tile's units newest first, and pushes each to the front of its list, so its list is the
    /// scan reversed; each of them gets it at its own front. Moving a tile away keeps only the
    /// contacts the new square finds and takes it out of the others' lists; a death empties
    /// both sides; a save keeps the lists and the stamps.
    #[test]
    fn contacts_follow_the_tile_scan_newest_first() {
        let mut fixture = colliding();
        let mut world = fixture.world(3);
        let placed = [(5.5, 5.5), (6.5, 5.5), (5.5, 6.5), (6.6, 5.6), (6.2, 6.2)];
        let ids: Vec<u32> =
            placed.iter().map(|&(x, y)| world.spawn(1, 1, x, y, None).unwrap()).collect();
        let slot = |world: &crate::world::World<'_>, i: usize| world.index_of(ids[i]).unwrap();
        let (b, d, c, e, s) = (0, 1, 2, 3, 4);
        let all: Vec<u32> = (0..5).map(|i| slot(&world, i)).collect();
        // The scan meets (5,5) B, (5,6) C, (6,5) E then D (E listed later), so S's list is
        // D, E, C, B: neither slot order (B, D, C, E) nor the scan's.
        assert_eq!(contacts(&world, all[s]), [all[d], all[e], all[c], all[b]]);
        for neighbour in [b, c, d, e] {
            assert_eq!(contacts(&world, all[neighbour])[0], all[s], "S at each front");
        }
        let mut bytes = std::vec![0u8; 1 << 20];
        let length = crate::save::save(&world, &mut bytes).unwrap() as usize;
        let mut copy = colliding();
        let mut loaded = copy.world(3);
        crate::save::load(&mut loaded, &bytes[..length]).unwrap();
        for index in &all {
            assert_eq!(contacts(&loaded, *index), contacts(&world, *index), "saved lists");
        }
        crate::digest::assert_loaded(&loaded, &mut world);
        // One tile up, its square holds only C's tile.
        world.relocate(all[s], 6.2, 7.1);
        assert_eq!(contacts(&world, all[s]), [all[c]]);
        for neighbour in [b, d, e] {
            assert!(!contacts(&world, all[neighbour]).contains(&all[s]), "left their lists");
        }
        world.unit_mut(all[c]).hit_points = 0;
        world.kill(all[c]);
        assert!(contacts(&world, all[s]).is_empty(), "the dead leave every list");
        assert!(contacts(&world, all[c]).is_empty(), "and keep none");
    }

    /// `EEUCResource::AddToTileLists` (006081eb) lists nothing once the resource is queued for
    /// delete (`+0x28`): a deleted resource moved to another tile keeps no stamp, where a
    /// living one and a dead unit of another class (the base slot, 00621259, has no such
    /// test) each take the next. (A deleted unit of any class is on no tile at all,
    /// `DeleteQueuedUnits` 0055f947 having taken it off, [`anchor`].)
    #[test]
    fn a_deleted_resource_is_not_listed_again() {
        let mut fixture = colliding();
        fixture.classes[3].unit_class = 1;
        let mut world = fixture.world(3);
        let tree = world.spawn(0, 3, 4.5, 4.5, None).unwrap();
        let fighter = world.spawn(1, 1, 8.5, 8.5, None).unwrap();
        let (tree, fighter) = (world.index_of(tree).unwrap(), world.index_of(fighter).unwrap());
        assert!(world.units()[tree as usize].listed > 0, "listed when placed");
        world.relocate(tree, 5.5, 4.5);
        assert_eq!(world.units()[tree as usize].listed, world.contacts.listings, "relisted");
        for index in [tree, fighter] {
            world.unit_mut(index).alive = false;
        }
        world.unit_mut(tree).deleted = true;
        world.unit_mut(tree).x = 6.5;
        world.moved(tree);
        assert_eq!(world.units()[tree as usize].listed, 0, "the deleted resource is skipped");
        world.unit_mut(fighter).x = 9.5;
        world.moved(fighter);
        assert_eq!(world.units()[fighter as usize].listed, world.contacts.listings, "not skipped");
    }

    /// Every list stays symmetric through a crowd walking through itself, and two runs give
    /// the same lists and checksums tick by tick.
    #[test]
    fn lists_stay_symmetric_and_runs_agree() {
        use crate::command::{Action, Command};
        let run = || {
            let mut fixture = colliding();
            let mut world = fixture.world(3);
            let mut sums = Vec::new();
            let mut sequence = 0;
            for row in 0..4u16 {
                for column in 0..3u16 {
                    let (x, y) = (2.5 + f32::from(column) * 0.4, 3.5 + f32::from(row) * 0.6);
                    let id = world.spawn(1, 1, x, y, None).unwrap();
                    let action = Action::Move { unit: id, goal: (9, 9 - row) };
                    world.submit(Command { tick: 0, player: 1, sequence, action }).unwrap();
                    sequence += 1;
                }
            }
            for _ in 0..200 {
                world.step();
                sums.push(world.checksum());
                for index in 0..world.unit_count {
                    for other in contacts(&world, index) {
                        assert!(contacts(&world, other).contains(&index), "symmetric");
                    }
                }
            }
            sums
        };
        assert_eq!(run(), run(), "one input, one game");
    }
}
