//! The player's unload order as the original runs it on a selection (`notes/movement.md` 5.4
//! and 4.1.9): `EEMUnloadTransport::Execute` (004bf756) orders the sender's whole selection,
//! one active group a movement kind, and the transports of a group that holds a loaded one
//! each take an unload goal at their own slot of the formation
//! (`EEActiveGroup::IssueMoveGoals_005db641` with a goal of type 8).
//!
//! The command arrives as one [`Action::Member`](crate::command::Action::Member) of order
//! [`UNLOAD`] per selected unit, the first and last marked, and the last runs the order on the
//! list. Read from the code and the disassembly of 004bf756, 005dee6a, 005db641, 005dd463,
//! 005dd18b, 005db33d, 005df3d5, 00615a1f, 00615cf5 and 00615f99 **[sure]**:
//!
//! 1. **The groups.** For each kind 1 to 4, the selection's units of that kind in the world
//!    with hit points, in the selection's order (`BuildFromSelection_005dd18b` with `param_3`
//!    1: no selection sort), join a new group, whose rates are computed in that order; then
//!    the group's members are sorted (`FUN_005dfd39`, `std::sort` with `FUN_005db33d`: of one
//!    stats object, fewer hit points first, else the slower top speed first).
//! 2. **The others move** (`FUN_005dee6a`): every member that is not a transport
//!    (`IsTransportContainerKind_00404b37`: unit classes 16, 17, 18, 29) with hit points leaves
//!    the group; those with hit points and speed join a second group, which moves to the
//!    tile's corner `(x, y)` (or, when a building of more than one tile on that tile refuses
//!    the unit passage, the corner of its footprint's edge tile nearest the unit, the last such
//!    unit's), facing from the second group's first member toward the tile's centre: a
//!    player's location goal keeping no formation, with no-engage and facing required
//!    (`EEUGLocation` 00614ce6 with 1, 1, 1), laid out and paired as any move, and one
//!    synchronized draw for its acknowledgement.
//! 3. **The template goal** (`EEUGUnloadTransport_00615a1f(leader, x, y, 0)`): its point goes
//!    through the leader's approach (slot 57) when the leader carries someone and accepts the
//!    point. The members are scanned for the first transport carrying someone, which becomes
//!    the goal's transport (`SetTransport_00615f99`). The scan's flag is kept from kind to kind
//!    and never cleared before a scan (`ebp-1`), so once a kind found one, every later kind
//!    takes its leader as the transport without scanning.
//! 4. **Accepted** (the flag set and the transport's class accepting the goal's point,
//!    `CanUnloadAtPoint_00615cbc`): the group's goal is the unload goal and its action 12001,
//!    which keeps formation (`DispatchGoal` 005dd463 sets `+0xb6`) and lays the group out
//!    (IssueMoveGoals): centred on the point's tile centre at the ground's height
//!    (`TileCentrePosition_0051200b`), facing `AngleToPoint` (005df3d5) from the first
//!    member's tile to the point, paired unless the formation is kept with small members and a
//!    brisk group. Each member carrying someone takes its own unload goal at its slot's floored
//!    tile (`EEUGUnloadTransport(member, ⌊x⌋, ⌊y⌋, 1)`, a player's goal, its point approached)
//!    when its class accepts it, and gives it as a plain move's (005dccee: the queue advances,
//!    the goal behind the head activated, before it is emptied); every other member a location goal at its slot that is not
//!    the player's, with no-engage, no facing and no capped search. Then the group's own route.
//! 5. **Refused**: the group's goal is a location goal at `(x, y, 0)` that is not the player's,
//!    with no-engage and facing 0 (`EEUGLocation_00614c86(x, y, 0, 0, 1, 0, …)`), action 8000:
//!    a plain move, its formation turned to 0.
//!
//! The refusal lists its alert (0x7c3b) for the sender (`World::raise_alert_event`). The
//! markers each group leaves (`ShowOrderMarkerEffects_004b12a2`: 0xb8, or 0xbb when a transport
//! took an unload goal) are the sender's interface: the plain moves' rings are
//! [`crate::order_markers`]'s, through `issue_move_goals`; the accepted unload's, after its goals
//! (`World::ring_unloaded`: 0xbb when a member took its own unload goal, else 0xb8), are
//! [`World::show_unload_markers`]'s (renderer 14).

use crate::active_groups::NEVER_GROUPED;
use crate::group_move::{FACING_REQUIRED, MEMBERS_MAX, Made, NOT_PLAYER, Slot};
use crate::world::World;

/// The unload's message type (`EEMUnloadTransport`, 0x68): its members carry the tile.
pub const UNLOAD: u8 = 0x68;

/// The facing of the move a refused unload gives (the goal's `+0x2c`, 0.0).
const FACING_ZERO: f32 = 0.0;

impl World<'_> {
    /// `EEMUnloadTransport::Execute` (004bf756) for `player`'s selection, the units `listed`,
    /// at tile `(x, y)`.
    pub(crate) fn order_group_unload(&mut self, player: u8, listed: &[u32], (x, y): (u32, u32)) {
        let side = self.map().side();
        if usize::from(player) >= crate::world::PLAYER_COUNT_MAX || x >= side || y >= side {
            return;
        }
        let mut ordered = [0u32; MEMBERS_MAX];
        let (count, leader) = self.selection_listed(player, listed, &mut ordered, false);
        if leader.and_then(|id| self.unit(id)).is_none() {
            return;
        }
        // `ebp-1`: whether a scan found a loaded transport, kept from kind to kind.
        let mut carried = false;
        for kind in 1..=4 {
            let mut group = [0u32; MEMBERS_MAX];
            let mut members = 0;
            for &id in &ordered[..count] {
                let Some(index) = self.selectable(player, id) else { continue };
                let unit = self.units()[crate::map::index(index)];
                if unit.hit_points > 0 && unit.class != NEVER_GROUPED && self.of_kind(index, kind) {
                    group[members] = index;
                    members += 1;
                }
            }
            if members == 0 {
                continue;
            }
            let slot = self.group_build(player, &group[..members]);
            self.sort_unloaders(&mut group[..members]);
            if let Some(slot) = slot {
                self.group_rerank(slot, &group[..members]);
                let object = self.moves.formations.of_selection(usize::from(player));
                self.moves.formations.groups[usize::from(slot - 1)] = object;
            }
            let kept = self.split_unloaders(player, &mut group[..members], (x, y));
            if kept > 0 {
                carried = self.unload_group(player, &group[..kept], (x, y), carried);
            }
        }
        assert!(count <= MEMBERS_MAX, "a bounded selection");
        assert!(x < side && y < side, "a tile of the map");
        assert!(count <= listed.len(), "only the listed units");
        assert!(usize::from(player) < crate::world::PLAYER_COUNT_MAX, "a player of the game");
    }

    /// `FUN_005dfd39`: the group's members sorted as the library's `std::sort` does with
    /// `FUN_005db33d`, which is not a strict weak order across stats objects
    /// ([`crate::stl_sort::sort_any_order`]). `BuildFromSelection_005dd18b` runs it on the
    /// group it filled when its `param_3` is 1: the unload, attack unit, explore and heal
    /// (`crate::selection_orders`).
    pub(crate) fn sort_unloaders(&self, group: &mut [u32]) {
        let count = group.len();
        crate::stl_sort::sort_any_order(group, &|a, b| self.unloader_before(*a, *b));
        assert_eq!(group.len(), count, "the same members");
        assert!(count <= MEMBERS_MAX, "a bounded group");
        assert!(group.iter().all(|i| self.units()[crate::map::index(*i)].alive), "living members");
    }

    /// `FUN_005db33d`: of one stats object (`u+0x34`: one owner's class), the one with fewer
    /// hit points goes first; else the slower (stats `+0xac`), or either when a speed is NaN.
    fn unloader_before(&self, a: u32, b: u32) -> bool {
        let (first, second) =
            (self.units()[crate::map::index(a)], self.units()[crate::map::index(b)]);
        if first.class == second.class && first.owner == second.owner {
            return first.hit_points < second.hit_points;
        }
        // The speeds of the owners' stats, with their upgrades, not of the class.
        let (fast, slow) = (
            self.kind(first.owner, first.class).maximum_velocity,
            self.kind(second.owner, second.class).maximum_velocity,
        );
        // `fcomp`: false when the second is below or equal, true otherwise (unordered too).
        let before = slow.partial_cmp(&fast).is_none_or(|o| o == core::cmp::Ordering::Greater);
        assert!(first.alive && second.alive, "members live");
        assert!(first.id != second.id || !before || slow.is_nan(), "never before itself");
        before
    }

    /// Group `slot`'s members in the order `members` gives, the rates left as they were
    /// computed (the sort moves the vector's elements and computes nothing).
    fn group_rerank(&mut self, slot: u16, members: &[u32]) {
        for (rank, &index) in members.iter().enumerate() {
            let unit = self.unit_mut(index);
            assert_eq!(unit.group, slot, "a member of the group");
            unit.group_rank = u16::try_from(rank).expect("a bounded group");
        }
        assert!(members.len() <= MEMBERS_MAX, "a bounded group");
        assert_ne!(slot, crate::active_groups::NO_GROUP, "a group");
        assert!(members.windows(2).all(|w| w[0] != w[1]), "each member once");
    }

    /// `FUN_005dee6a`: keeps the group's transports with hit points, in order, and moves the
    /// others that can (the module's notes, 2). Returns how many members are kept.
    fn split_unloaders(&mut self, player: u8, group: &mut [u32], (x, y): (u32, u32)) -> usize {
        let (mut kept, mut movers, mut moving) = (0, [0u32; MEMBERS_MAX], 0);
        #[allow(clippy::cast_precision_loss, reason = "a tile of the map")]
        let mut point = (x as f32, y as f32);
        for at in 0..group.len() {
            let index = group[at];
            let unit = self.units()[crate::map::index(index)];
            let class = self.class_of(&unit).unit_class;
            if unit.hit_points >= 1 && crate::transport::KINDS.contains(&class) {
                group[kept] = index;
                kept += 1;
                continue;
            }
            self.group_leave(index);
            if unit.hit_points > 0 && self.class_of(&unit).maximum_velocity > 0.0 {
                point = self.mover_point(&unit, (x, y));
                movers[moving] = index;
                moving += 1;
            }
        }
        if moving > 0 {
            self.move_unloaders(player, &movers[..moving], (x, y), point);
        }
        assert!(kept + moving <= group.len(), "each member once");
        assert!(moving <= MEMBERS_MAX, "a bounded group");
        assert!(point.0 >= 0.0 && point.1 >= 0.0, "a corner on the map");
        assert!(group[..kept].iter().all(|i| self.units()[crate::map::index(*i)].alive));
        kept
    }

    /// Where `FUN_005dee6a` sends unit `unit` (004deef9..004def9a): the tile's corner, or, when
    /// the unit is on the map and the first unit listed on the tile, newest first, that covers
    /// more than one tile and refuses it passage (unit slot 18) has an edge tile on the map
    /// nearest it (`NearestFootprintTile_0061680d`), that tile's corner.
    /// `SplitOffOtherUnitsToMoveToTile_005deb70` takes its point the same way.
    pub(crate) fn mover_point(&self, unit: &crate::units::Unit, (x, y): (u32, u32)) -> (f32, f32) {
        #[allow(clippy::cast_precision_loss, reason = "a tile of the map")]
        let corner = (x as f32, y as f32);
        if unit.held || self.map().tile(x, y).is_none() {
            return corner;
        }
        let mut listed = crate::lookup::tile_units();
        let count = self.listed_on((x, y), &mut listed);
        let side = self.map().side();
        for &at in &listed[..count] {
            let other = self.units()[crate::map::index(at)];
            let size = self.class_of(&other).tile_size;
            if size <= 1 || self.lets_pass(&other, unit) {
                continue;
            }
            let near = crate::group_move::nearest_footprint_tile(
                self.anchor_tile(unit),
                self.anchor_tile(&other),
                size,
            );
            if near.0 < side && near.1 < side {
                #[allow(clippy::cast_precision_loss, reason = "a tile of the map")]
                return (near.0 as f32, near.1 as f32);
            }
        }
        assert!(count <= listed.len(), "a bounded list");
        assert!(x < side && y < side, "a tile of the map");
        assert!(corner.0 >= 0.0 && corner.1 >= 0.0, "a corner");
        corner
    }

    /// The second group of `FUN_005dee6a` (005defdb..005df0f5): `movers` move to `point`
    /// facing from the group's first member toward the centre of tile `(x, y)`, and one member
    /// is drawn for the acknowledgement (`RandomIntInRange_005531c2`).
    fn move_unloaders(
        &mut self,
        player: u8,
        movers: &[u32],
        (x, y): (u32, u32),
        point: (f32, f32),
    ) {
        let mut group = [0u32; MEMBERS_MAX];
        group[..movers.len()].copy_from_slice(movers);
        // The second group takes the first group's formation object, the selection's.
        let object = self.moves.formations.of_selection(usize::from(player));
        if let Some(slot) = self.group_build(player, movers) {
            self.moves.formations.groups[usize::from(slot - 1)] = object;
        }
        // `fild`, `fadd 0.5`, stored; less the leader's position, stored; negated.
        let leader = self.units()[crate::map::index(movers[0])];
        #[allow(clippy::cast_precision_loss, reason = "a tile of the map")]
        let (centre_x, centre_y) = (x as f32 + 0.5, y as f32 + 0.5);
        let (dx, dy) = (centre_x - leader.x, centre_y - leader.y);
        let yaw = rts_engine::trig::arc_tan2(-dx, dy).store();
        let left = self.issue_move_goals(
            player,
            &mut group[..movers.len()],
            [point.0, point.1, 0.0],
            (yaw, FACING_REQUIRED),
        );
        if left > 0 {
            let high = u32::try_from(left - 1).expect("a bounded group");
            let _ = self.random_integer(0, high);
        }
        assert!(!movers.is_empty(), "a group to move");
        assert!(yaw.is_finite(), "a facing");
        assert!(movers.len() <= MEMBERS_MAX, "a bounded group");
        assert!(left <= movers.len(), "only the movers stay in it");
    }

    /// Execute's goal for one kind's transports `group` (004bf80a..004bf9ab), after the others
    /// left: the scan, then the unload or the plain move. Returns the scan's flag.
    fn unload_group(
        &mut self,
        player: u8,
        group: &[u32],
        (x, y): (u32, u32),
        carried: bool,
    ) -> bool {
        let leader = group[0];
        let mut found = leader;
        let mut carry = carried;
        if !carry {
            for &index in group {
                found = index;
                carry = self.loaded_transport(index);
                if carry {
                    break;
                }
            }
        }
        // The template goal is made for the leader, so its point is the leader's approach.
        let target = (i32::try_from(x).expect("a tile"), i32::try_from(y).expect("a tile"));
        let point = self.unload_point(leader, target).point;
        let on_map = u32::try_from(point.0).ok().zip(u32::try_from(point.1).ok());
        let accepted = carry && on_map.is_some_and(|tile| self.transport_unloads_at(found, tile));
        let slot = self.units()[crate::map::index(leader)].group;
        match on_map.filter(|_| accepted) {
            Some(tile) => {
                if slot != crate::active_groups::NO_GROUP {
                    self.group_keep(slot, true);
                }
                self.issue_unload_goals(player, group, tile);
            }
            None => {
                // The transport last scanned carrying someone, Execute lists the refusal's alert
                // for the sender at the tile (`MinimapFlare_0055eda6` kind 2, 0x7c3b).
                if self.loaded_transport(found) {
                    let at = (i32::try_from(x).expect("a tile"), i32::try_from(y).expect("a tile"));
                    let _ = self.raise_alert_event(player, at, crate::transport::UNLOAD_REFUSED);
                }
                #[allow(clippy::cast_precision_loss, reason = "a tile of the map")]
                let goal = [x as f32, y as f32, 0.0];
                let mut members = [0u32; MEMBERS_MAX];
                members[..group.len()].copy_from_slice(group);
                let members = &mut members[..group.len()];
                self.issue_move_goals(player, members, goal, (FACING_ZERO, NOT_PLAYER));
            }
        }
        assert!(!group.is_empty(), "a group with members");
        assert!(!accepted || carry, "only a found transport unloads");
        assert!(carry || !carried, "the flag is never cleared");
        assert!(group.contains(&found), "the transport is a member");
        assert!(!accepted || on_map.is_some(), "an accepted point is on the map");
        carry
    }

    /// `IssueMoveGoals_005db641` for the unload goal at tile `tile` (the module's notes, 4).
    #[allow(clippy::large_stack_arrays, reason = "a selection's at most, no allocation")]
    fn issue_unload_goals(&mut self, player: u8, group: &[u32], tile: (u32, u32)) {
        let count = group.len();
        let (speed, lasting) = self.move_speed(group);
        let slot = self.units()[crate::map::index(group[0])].group;
        // `AngleToPoint_005df3d5(first member's tile, point)`: the integers' differences on
        // the stack, each passed as a float.
        let first = self.units()[crate::map::index(group[0])];
        let from = self.anchor_tile(&first);
        let (dx, dy) =
            (i64::from(tile.0) - i64::from(from.0), i64::from(tile.1) - i64::from(from.1));
        #[allow(clippy::cast_precision_loss, reason = "tiles of a map")]
        let yaw = rts_engine::trig::arc_tan2(-(dx as f32), dy as f32).store();
        // `GetDestination` (00615c6f): the tile's centre at the ground's height.
        #[allow(clippy::cast_precision_loss, reason = "a tile of the map")]
        let (cx, cy) = (tile.0 as f32 + 0.5, tile.1 as f32 + 0.5);
        let height = self.map().height_at(cx, cy).unwrap_or(0.0);
        let centre = [cx, cy, height];
        let object = if lasting {
            self.moves.formations.groups[usize::from(slot - 1)]
        } else {
            self.moves.formations.of_selection(usize::from(player))
        };
        self.moves.formations.objects[usize::from(object)].yaw = yaw;
        let mut slots = [Slot::default(); MEMBERS_MAX];
        self.layout(object, group, (centre, yaw), &mut slots[..count]);
        // 12001 keeps formation, so only small members in a brisk group keep their slots.
        let small = self.largest_inner(group) < crate::group_move::SMALL;
        if !(small && speed > crate::group_move::BRISK) {
            self.pair(group, centre, &mut slots[..count]);
        }
        let pace = if lasting { 0 } else { crate::group_move::pace_of(speed) };
        let mut took = false;
        for (at, held) in slots[..count].iter().enumerate() {
            let Some(member) = held.member else { continue };
            let index = group[member];
            let unit = self.unit_mut(index);
            unit.lane = crate::group_move::lane(at, count);
            unit.formation_slot = Some(u16::try_from(at).expect("a bounded group"));
            if self.unload_at_slot(player, index, held.point) {
                took = true;
                continue;
            }
            let plain = Made { player: false, capped: false };
            let none = crate::behavior::Facing::NONE;
            self.send_member(player, index, (held.point, none), (false, pace), plain);
        }
        // 005dd5e0: the rings (`crate::order_markers`), 0xbb when a member took its unload goal,
        // else 0xb8, on the group's members, before its route.
        self.ring_unloaded(player, (group, slot, lasting), object, took);
        // 005dcdc5: the group's own route for every member (`crate::cluster_paths`).
        if lasting && self.moves.groups.slots[usize::from(slot - 1)].count > 0 {
            let (members, members_count) = self.group_members(slot);
            self.request_cluster_paths(slot, &members[..members_count], (cx, cy));
        }
        assert!(count <= MEMBERS_MAX, "a bounded group");
        assert!(yaw.is_finite(), "a facing");
        assert!(height.is_finite(), "a centre at the ground's height");
        assert!(object != crate::formation_objects::NO_OBJECT, "a formation to lay out");
        assert!(cx > 0.0 && cy > 0.0, "a tile's centre");
    }

    /// The rings after the unload's goals (`ShowOrderMarkerEffects_004b12a2` from
    /// `IssueMoveGoals_005db641`): the lasting group's members in the order they joined, else
    /// `group`, in the formation of the object `object` laid them out by; 0xbb when a member
    /// `took` its own unload goal, else 0xb8 as a move's.
    fn ring_unloaded(
        &mut self,
        player: u8,
        (group, slot, lasting): (&[u32], u16, bool),
        object: u16,
        took: bool,
    ) {
        let (mut members, mut held) = ([0u32; MEMBERS_MAX], group.len());
        if lasting {
            (members, held) = self.group_members(slot);
        } else {
            members[..held].copy_from_slice(group);
        }
        let formation = self.moves.formations.objects[usize::from(object)].formation;
        let formation = formation.min(crate::group_move::FORMATION);
        if took {
            self.show_unload_markers(&members[..held], formation, player);
        } else {
            let order = crate::order_markers::Order {
                record: crate::order_markers::MOVE,
                target: None,
                player,
                queue: 0,
            };
            self.show_order_markers(&members[..held], formation, order);
        }
        assert!(held <= MEMBERS_MAX, "a bounded group");
        assert!(!group.is_empty(), "a group with members");
    }

    /// A loaded transport's own unload goal at its slot `point`, floored (005dc79f..005dc850):
    /// whether its class accepted it and it took the goal, marked routed (`+0x1d`).
    fn unload_at_slot(&mut self, player: u8, index: u32, point: [f32; 3]) -> bool {
        if !self.loaded_transport(index) {
            return false;
        }
        let floor = crate::closest_tile::floor;
        let side = i64::from(self.map().side());
        let (x, y) = (floor(point[0]), floor(point[1]));
        if !(0..side).contains(&x) || !(0..side).contains(&y) {
            return false;
        }
        let tile = (u16::try_from(x).expect("on the map"), u16::try_from(y).expect("on the map"));
        // Marked after the entry instead, the mark dropped the waypoints PrepareToMove had just
        // put in front of the goal, and the goal behind them: the ship stopped at the first.
        if !self.unload_goal(player, index, tile, true) {
            return false;
        }
        assert!(self.units()[crate::map::index(index)].alive, "a living transport");
        assert!(x < side && y < side, "on the map");
        assert!(x >= 0 && y >= 0, "on the map");
        true
    }
}

#[cfg(test)]
mod tests {
    use super::UNLOAD;
    use crate::group_move::{FIRST, LAST};
    use crate::transport::Ferry;
    use crate::units::Order;
    use crate::world::World;
    use crate::world::tests::Fixture;

    /// The fixture with a land transport (class 5, unit class 16) holding two population and
    /// unloading within 2 tiles, that the fighters (class 1, population 1) fit in.
    fn with_transport() -> Fixture {
        let mut fixture = Fixture::new();
        let mut transport = fixture.classes[1];
        transport.unit_class = crate::transport::KINDS[0];
        (transport.transport_capacity, transport.load_range, transport.unload_range) =
            (2, 1.5, 2.0);
        (transport.attack, transport.combat_type, transport.hit_points) = (0.0, None, 100);
        transport.outer_collision_sphere = 1.0;
        fixture.classes.push(transport);
        fixture.classes[1].fits[0] = true;
        fixture.classes[1].population = 1;
        fixture
    }

    /// `units` as the members of one unload at `tile`, in order.
    fn unload(world: &mut World<'_>, units: &[u32], tile: (u32, u32)) {
        for (at, &unit) in units.iter().enumerate() {
            let mut marks = 0;
            if at == 0 {
                marks |= FIRST;
            }
            if at + 1 == units.len() {
                marks |= LAST;
            }
            world.order_member(1, (UNLOAD, unit), tile, marks);
        }
    }

    /// Two loaded transports and a fighter, unloaded at a tile (`EEMUnloadTransport::Execute`
    /// 004bf756): the fighter leaves the transports' group and moves to the tile's corner by
    /// a group of its own, which draws once for its acknowledgement; each transport takes an
    /// unload goal of its own at its slot, not the same tile, and the transports' group keeps
    /// formation (12001). Nothing happens before the last member, and two runs agree.
    #[test]
    fn each_loaded_transport_unloads_at_its_slot_and_the_rest_move() {
        let run = || {
            let mut fixture = with_transport();
            let mut world = fixture.world(3);
            let transports = [6.5f32, 8.5].map(|x| world.spawn(1, 5, x, 6.5, None).unwrap());
            let fighter = world.spawn(1, 1, 7.5, 9.5, None).unwrap();
            for (at, &transport) in transports.iter().enumerate() {
                let rider = world.spawn(1, 1, 3.5 + at as f32, 3.5, None).unwrap();
                let (index, host) =
                    (world.index_of(rider).unwrap(), world.index_of(transport).unwrap());
                world.board(index, host);
            }
            assert!(transports.iter().all(|t| world.aboard(*t).0 == 1), "each carries one");
            let state = world.random.state();
            world.order_member(1, (UNLOAD, transports[0]), (6, 4), FIRST);
            assert_eq!(world.random.state(), state, "the order waits for its last member");
            unload(&mut world, &[transports[0], transports[1], fighter], (6, 4));
            let mut expected = rts_engine::random::Random::with_state(state);
            let _ = expected.integer_stored(0, 0);
            assert_eq!(world.random.state(), expected.state(), "one draw, the fighter's group");
            let goal = |id: u32, world: &World<'_>| match world.unit(id).unwrap().order {
                Order::Move { goal } => goal,
                other => panic!("a move: {other:?}"),
            };
            assert_eq!(goal(fighter, &world), (6, 4), "the fighter moves to the tile");
            let points: [(u16, u16); 2] = transports.map(|t| match world.unit(t).unwrap().ferry {
                Ferry::Unloading { x, y } => (x, y),
                other => panic!("unloading: {other:?}"),
            });
            assert_ne!(points[0], points[1], "each at its own slot");
            for point in points {
                assert!(point.0.abs_diff(6) <= 2 && point.1.abs_diff(4) <= 2, "near the tile");
            }
            let (fighter_group, transport_group) =
                (world.unit(fighter).unwrap().group, world.unit(transports[0]).unwrap().group);
            assert_ne!(fighter_group, transport_group, "two groups");
            let kept = world.moves.groups.slots[usize::from(transport_group - 1)].keep;
            assert!(kept, "the unload keeps formation");
            world.checksum()
        };
        assert_eq!(run(), run(), "deterministic");
    }

    /// A transport with nobody aboard is not unloaded: its group moves to the tile as a goal
    /// that is not the player's, facing 0, and no member is drawn for.
    #[test]
    fn an_empty_transport_only_moves() {
        let mut fixture = with_transport();
        let mut world = fixture.world(3);
        let transport = world.spawn(1, 5, 6.5, 6.5, None).unwrap();
        let state = world.random.state();
        unload(&mut world, &[transport], (10, 10));
        assert_eq!(world.random.state(), state, "no draw");
        let unit = world.unit(transport).unwrap();
        assert_eq!(unit.ferry, Ferry::None, "not unloading");
        assert!(matches!(unit.order, Order::Move { goal: (10, 10) }), "moving there");
        let group = world.moves.groups.slots[usize::from(unit.group - 1)];
        assert!(!group.keep, "a plain move keeps no formation");
    }

    /// A loaded transport's unload goal takes the place of its queue as a plain move's does
    /// (`IssueMoveGoals_005db641`, 005dccee..005dcd03): the queue advances first, so the goal
    /// behind the head is activated and thrown away. An explore goal waiting there shuffles its
    /// rings; with nothing waiting the order draws nothing.
    #[test]
    fn an_unload_activates_the_goal_behind_the_head_first() {
        use crate::behavior::{Goal, Target};
        let carries = |fixture: &mut Fixture| {
            let soldier = &mut fixture.classes[1];
            soldier.unit_class = crate::transport::KINDS[0];
            (soldier.transport_capacity, soldier.load_range, soldier.unload_range) = (2, 1.5, 2.0);
            soldier.population = 1;
            soldier.fits[0] = true;
        };
        crate::behavior::tests::with_script_and(0, carries, |world| {
            let mut drew = [false; 2];
            for (waits, drew) in [false, true].into_iter().zip(&mut drew) {
                let transport = world.spawn(1, 1, 6.5, 6.5, None).unwrap();
                let rider = world.spawn(1, 1, 4.5, 4.5, None).unwrap();
                let host = world.index_of(transport).unwrap();
                world.board(world.index_of(rider).unwrap(), host);
                assert_eq!(world.aboard(transport).0, 1, "one aboard");
                world.order_move(1, transport, (8, 6));
                if waits {
                    let explore =
                        Goal { target: Target::explore((6, 6)), player: true, attempts: 0 };
                    world.append_goal(host, explore);
                }
                let before = world.random.state();
                unload(world, &[transport], (6, 4));
                *drew = world.random.state() != before;
                let unit = *world.unit(transport).unwrap();
                assert!(matches!(unit.goal.target, Target::Unload { .. }), "{:?}", unit.goal);
                assert!(unit.queued.is_empty(), "the unload stands alone");
            }
            assert_eq!(drew, [false, true], "only the explorer's shuffle draws");
        });
    }

    /// The members' sort (`FUN_005db33d`): of one class, fewer hit points first; of two, the
    /// slower first.
    #[test]
    fn the_members_sort_by_hit_points_then_speed() {
        let mut fixture = with_transport();
        fixture.classes[5].maximum_velocity = 0.5;
        fixture.classes[1].maximum_velocity = 2.0;
        let mut world = fixture.world(3);
        let ids =
            [(5, 4.5), (1, 6.5), (5, 8.5)].map(|(c, x)| world.spawn(1, c, x, 6.5, None).unwrap());
        let indices = ids.map(|id| world.index_of(id).unwrap());
        world.unit_mut(indices[0]).hit_points = 90;
        world.unit_mut(indices[2]).hit_points = 40;
        assert!(world.unloader_before(indices[2], indices[0]), "fewer hit points first");
        assert!(!world.unloader_before(indices[0], indices[2]), "not the other way");
        assert!(world.unloader_before(indices[0], indices[1]), "the slower first");
        let mut group = indices;
        world.sort_unloaders(&mut group);
        assert_eq!(group, [indices[2], indices[0], indices[1]], "the transports, then the fighter");
    }
}
