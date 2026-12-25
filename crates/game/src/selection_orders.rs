//! The orders on the selection that run once on the whole list, as their `Execute` does
//! (`notes/network_messages.md` 8.2): attack unit (0x4c), gather (0x51), repair (0x57), drop
//! off (0x61), add patrol point (0x72), patrol (0x73), explore (0x79), replant farms (0x81),
//! smart farmers (0x8f), heal (0x92) and attack ground (0x9f).
//!
//! Each arrives as `Action::Member`s, one per selected unit, first and last marked
//! (`crate::group_move::member_of`). The members only list their units; the last runs the
//! order's `Execute` on the list in the selection's order (`World::selection_listed`, already
//! sorted by `Action::SortSelection` for the orders that sort): it builds the groups the
//! original builds (`BuildFromSelection_005dd18b`, by movement kind 1 to 4 or all at once),
//! filters them as it does, gives each kept member its plain order (the port's per-unit
//! order, standing for `EEActiveGroup::DispatchGoal`), and makes the acknowledgement's
//! synchronized draw (`RandomIntInRange_005531c2(0, n − 1)` for the member handed to the
//! player's slot 35) for each group left with members, at the point the original makes it:
//!
//! | Order | Groups | Filter | Draws |
//! | --- | --- | --- | --- |
//! | attack unit (004b3958) | kinds 1–4, members sorted | `FUN_005de49c`, then `FUN_005de545`'s split | per kind: the split-off movers' (after their move), then the attackers' (before their goals) |
//! | gather (004b6cbe) | all, sorted | `FUN_005de859`'s split | the movers', the hunters', then the gatherers', each after its goals |
//! | repair (004bb27c) | all, sorted | `SplitOffOtherUnitsToMoveToTile_005deb70` | the movers' after their move, then the builders' after their build queues |
//! | drop off (004b586f) | all, sorted | `SplitOffOtherUnitsToMoveToTile_005deb70` | the movers' after their move, then the citizens' after their goals |
//! | add patrol point (004b2f61) | kinds 1–4, sorted | `FUN_005dee09`, `FUN_005de44a` | per kind, the new point's three, then after the goals the group's; none of the latter when the leader already patrols |
//! | patrol (004ba255) | kinds 1–4, sorted | `FUN_005dee09` | per kind, after the goals |
//! | explore (004b6202) | kinds 1–4, members sorted | `FUN_005dee09` | per kind, after the goals |
//! | replant farms (004bb625) | none | the selection's granaries, and nothing unless its first unit is one | none ([`World::execute_replant`]) |
//! | smart farmers (004be8b4) | all, sorted | `FUN_005de807` | one, after every member's farm |
//! | heal (004b74e0) | kinds 1–4, members sorted | none | per kind, after the goals |
//! | attack ground (004b35b1) | kinds 1–4, sorted | `FUN_005de7cb` | per kind, before the goals |
//!
//! "Sorted" is the selection's own sort before the groups are filled (`param_3` 0); "members
//! sorted" is the new group's (`param_3` 1, `FUN_005dfd39` with `FUN_005db33d`): of one class
//! the fewer hit points first, else the slower.
//!
//! The split-off movers (attack, gather, repair, drop off) walk as one group of their own to the target's tile: a
//! location goal with the facing required and no engaging, its yaw from the movers' leader to
//! the tile's centre (`UMArcTan2`), through `IssueMoveGoals_005db641`
//! ([`World::issue_move_goals`]), the group's shift flag carried. Airplanes, the Airport and
//! carriers take `DispatchGoal`'s own branches (`crate::air_dispatch`), as does a gather on the
//! resource a member already gathers from. The two patrols give each kind's group one
//! patrol goal, as `Execute` does: one new patrol group a kind for the point added, and the
//! leader's town and nearest point for every member of the Patrol button's. The rest of
//! `DispatchGoal`'s work for each kept member is the port's plain order **[port: the per-unit
//! orders stand for the group goal]**; heal's branch (0x3e81) is whole there: the members that would heal the target take
//! the heal goal, the rest with speed walk to the target's place, and held airplanes take
//! launch goals there. So is attack ground's (0x7d2, `World::order_attack_ground_queued`). The
//! sounds are the view's and not made here, and of these orders only attack ground rings
//! (`FUN_004b12a2`, `crate::order_markers`).

use crate::behavior::Target;
use crate::command::{Action, Command, Queued};
use crate::group_move::{FACING_REQUIRED, MEMBERS_MAX, QUEUED};
use crate::world::World;
use core::cmp::Ordering;

/// The message types run on the list.
pub const ATTACK: u8 = 0x4c;
pub const GATHER: u8 = 0x51;
pub const REPAIR: u8 = 0x57;
pub const DROP_OFF: u8 = 0x61;
pub const ADD_PATROL_POINT: u8 = 0x72;
/// The Patrol button's message (`EEMPatrol`), which has no plain order: −1 patrols the
/// leader's town.
pub const PATROL: u8 = 0x73;
pub const EXPLORE: u8 = 0x79;
/// The Replant Farms button's message (`EEMReplantFarms` with -1), which has no plain order: a
/// replant naming one granary is an order of its own (`Action::Replant`).
pub const REPLANT: u8 = 0x81;
pub const SMART_FARMERS: u8 = 0x8f;
pub const HEAL: u8 = 0x92;
pub const ATTACK_GROUND: u8 = 0x9f;
/// Every order this module runs.
pub const LISTED: [u8; 11] = [
    ATTACK,
    GATHER,
    REPAIR,
    DROP_OFF,
    ADD_PATROL_POINT,
    PATROL,
    EXPLORE,
    REPLANT,
    SMART_FARMERS,
    HEAL,
    ATTACK_GROUND,
];

/// Object 0x42, kept by the attack's filters and moving without speed (`FUN_005dee09`).
const STAYS: u16 = 0x42;
/// Unit kind 15 (`class+0x4cc`): the carriers, which the attack keeps.
pub(crate) const CARRIER_KIND: i32 = 15;
/// The objects the attack's first filter keeps without an attack (`FUN_005de49c`).
const UNARMED_ATTACKERS: [u16; 4] = [0xb6, 0x294, 0x1ff, 0x5a];
/// The priests' unit classes (13, 14, 26).
const PRIESTS: [i32; 3] = [13, 14, 26];
/// Citizens and fishing boats (unit classes 6 and 22).
const WORKERS: [i32; 2] = [6, 22];
/// The family of the animals a gatherer's group hunts (`class+0x4c4` 0x11).
const HUNTED_FAMILY: i32 = 0x11;
/// The formation a new group is made with (`FUN_004d7cfc(0)`).
const SHORT_LINE: u8 = 0;
/// The path point (object 0xdf).
const PATH_POINT: u16 = 0xdf;
/// The move's message type, whose sort test always sorts (`World::sort_for`).
const MOVE: u8 = 0x4d;

const _: () = assert!(LISTED.len() == 11, "eleven orders");

/// Whether order `order` runs once on its members' list (this module).
pub fn runs_on_list(order: u8) -> bool {
    LISTED.contains(&order)
}

/// The plain action a member of order `order` stands for: `a` the target (the granary, the
/// point's or the tile's x), `b` the shift flag (its y; 0 for the rest); none for an order not run
/// here or fields that do not fit it. Smart farmers' first member is the run's to mark.
pub fn member(order: u8, unit: u32, (a, b): (u32, u32)) -> Option<Action> {
    let shifted = |queued: Queued, plain: Action| match b {
        0 => Some(plain),
        1 => Some(Action::Queue { unit, order: queued }),
        _ => None,
    };
    let plain = match order {
        ATTACK => shifted(Queued::Attack { target: a }, Action::Attack { unit, target: a })?,
        GATHER => shifted(Queued::Gather { target: a }, Action::Gather { unit, target: a })?,
        REPAIR => shifted(Queued::Construct { target: a }, Action::Construct { unit, target: a })?,
        DROP_OFF if b == 0 => Action::DropOff { unit, building: a },
        ADD_PATROL_POINT | ATTACK_GROUND => {
            let (Ok(x), Ok(y)) = (u16::try_from(a), u16::try_from(b)) else { return None };
            match order {
                ATTACK_GROUND => Action::AttackGround { unit, tile: (x, y) },
                _ => Action::Patrol { unit, x, y },
            }
        }
        EXPLORE if (a, b) == (0, 0) => Action::Explore { unit },
        // `b` the Shift byte the message carries, which `Execute` never reads.
        SMART_FARMERS if b <= 1 => Action::SmartFarmers { unit, granary: a, first: false },
        HEAL if b == 0 => Action::Heal { unit, target: a },
        _ => return None,
    };
    let ordered = plain.queued().map_or(plain, |(queued, _)| queued).ordered_unit();
    assert_eq!(ordered, Some(unit), "the member's own order");
    assert!(runs_on_list(order), "an order run on its list");
    Some(plain)
}

/// `plain` as an order run on its list and its fields ([`member`]'s inverse); none for any
/// other action.
pub fn fields(plain: Action) -> Option<(u8, u32, u32, u32)> {
    let fields = match plain {
        Action::Attack { unit, target } => (ATTACK, unit, target, 0),
        Action::Gather { unit, target } => (GATHER, unit, target, 0),
        Action::Construct { unit, target } => (REPAIR, unit, target, 0),
        Action::DropOff { unit, building } => (DROP_OFF, unit, building, 0),
        Action::Queue { unit, order: Queued::Attack { target } } => (ATTACK, unit, target, 1),
        Action::Queue { unit, order: Queued::Gather { target } } => (GATHER, unit, target, 1),
        Action::Queue { unit, order: Queued::Construct { target } } => (REPAIR, unit, target, 1),
        Action::Patrol { unit, x, y } => (ADD_PATROL_POINT, unit, u32::from(x), u32::from(y)),
        Action::Explore { unit } => (EXPLORE, unit, 0, 0),
        // The run lists the farms at its first farmer (`World::execute_listed`).
        Action::SmartFarmers { unit, granary, .. } => (SMART_FARMERS, unit, granary, 0),
        Action::Heal { unit, target } => (HEAL, unit, target, 0),
        Action::AttackGround { unit, tile: (x, y) } => {
            (ATTACK_GROUND, unit, u32::from(x), u32::from(y))
        }
        _ => return None,
    };
    let plain = match plain {
        Action::SmartFarmers { unit, granary, .. } => {
            Action::SmartFarmers { unit, granary, first: false }
        }
        other => other,
    };
    assert!(runs_on_list(fields.0), "an order run on its list");
    assert_eq!(member(fields.0, fields.1, (fields.2, fields.3)), Some(plain), "the inverse");
    Some(fields)
}

/// A group: unit indices, in the selection's order.
pub(crate) struct Group {
    pub(crate) units: [u32; MEMBERS_MAX],
    pub(crate) count: usize,
}

impl Group {
    pub(crate) const EMPTY: Group = Group { units: [0; MEMBERS_MAX], count: 0 };

    pub(crate) fn push(&mut self, index: u32) {
        assert!(self.count < MEMBERS_MAX, "a bounded group");
        self.units[self.count] = index;
        self.count += 1;
    }

    pub(crate) fn members(&self) -> &[u32] {
        assert!(self.count <= MEMBERS_MAX, "a bounded group");
        &self.units[..self.count]
    }
}

impl World<'_> {
    /// A member of an order run on its list (`command`, an `Action::Member`): listed, and the
    /// last runs the order ([`World::execute_listed`]).
    pub(crate) fn order_listed_member(&mut self, command: Command) {
        let Action::Member { order, unit, a, b, marks } = command.action else {
            unreachable!("a member")
        };
        assert!(runs_on_list(order), "an order run on its list");
        let Some(members) = self.list_member(command.player, unit, marks) else { return };
        self.execute_listed(command, members.units(), (a, b));
        assert!(members.units().contains(&unit), "the last member is listed");
    }

    /// The last member of order `order` (`command`'s player, `(a, b)` its fields): `Execute`
    /// on `units`, the members listed in the order they came.
    pub(crate) fn execute_listed(
        &mut self,
        command: Command,
        units: &[u32],
        (a, b): (u32, u32),
    ) -> u32 {
        let Action::Member { order, .. } = command.action else { unreachable!("a member") };
        assert!(runs_on_list(order), "an order run on its list");
        assert!(units.len() <= MEMBERS_MAX, "a bounded list");
        // `BuildFromSelection_005dd18b` sorts the selection first, inside `Execute`, for the
        // orders that sort, past their own tests (`World::sort_for`); a sort the decoder of the
        // original's message sent ahead (`Action::SortSelection`) left it clean already.
        // The patrol orders read the selection's leader before that (`GetGroupLeader_004039d7` at
        // 004b2f8d and 004ba28d): the first unit as it was selected.
        let selected = self.selection_leader(command.player);
        let aimed = matches!(order, GATHER | REPAIR | DROP_OFF | PATROL | SMART_FARMERS);
        self.sort_for(command.player, order, if aimed { a } else { u32::MAX });
        let mut ordered = [0u32; MEMBERS_MAX];
        let (count, leader) = self.selection_listed(command.player, units, &mut ordered, false);
        let patrols = matches!(order, ADD_PATROL_POINT | PATROL);
        let leader = selected.filter(|_| patrols).or(leader);
        if order == ADD_PATROL_POINT {
            return self.execute_add_patrol_point(command, (&ordered[..count], leader), (a, b));
        }
        let Some(leader) = leader else { return 0 };
        let listed = (&ordered[..count], leader);
        let draws = match order {
            ATTACK => self.execute_attack(command, listed, (a, b)),
            GATHER => self.execute_gather(command, listed.0, (a, b)),
            REPAIR => self.execute_repair(command, listed.0, (a, b)),
            DROP_OFF => self.execute_drop_off(command, listed.0, a),
            PATROL => self.execute_patrol(command, units, (leader, a)),
            REPLANT => self.execute_replant(command.player, listed),
            EXPLORE | HEAL => self.execute_per_kind(command, listed.0, (a, b)),
            ATTACK_GROUND => self.execute_attack_ground(command, listed.0, (a, b)),
            _ => self.execute_smart_farmers(command, listed.0, a),
        };
        assert!(draws <= 12, "at most three groups of each of four kinds");
        draws
    }

    /// `BuildFromSelection_005dd18b` with kind `kind` (0 every unit): the listed units the
    /// player may order with hit points, not object 0x182 (`MoveUnitIntoGroup_005db455`).
    /// Each is taken out of the group it was in, whatever the order's filters then leave it.
    fn listed_group(&mut self, player: u8, listed: &[u32], kind: u8) -> Group {
        let mut group = Group::EMPTY;
        for &id in listed {
            let Some(index) = self.walks_or_held(player, id) else { continue };
            let unit = self.units()[crate::map::index(index)];
            if unit.hit_points == 0 || (kind != 0 && !self.of_kind(index, kind)) {
                continue;
            }
            self.group_leave(index);
            if unit.class != crate::active_groups::NEVER_GROUPED {
                group.push(index);
            }
        }
        assert!(group.count <= listed.len(), "only listed units");
        assert!(kind <= 4, "kinds 0 to 4");
        group
    }

    /// `BuildFromSelection_005dd18b` with `param_3` 1 (attack unit, explore and heal): the group
    /// as [`World::listed_group`] fills it, its members then sorted (`FUN_005dfd39`,
    /// [`World::sort_unloaders`]), before any filter.
    fn sorted_group(&mut self, player: u8, listed: &[u32], kind: u8) -> Group {
        let mut group = self.listed_group(player, listed, kind);
        let count = group.count;
        self.sort_unloaders(&mut group.units[..count]);
        assert!((1..=4).contains(&kind), "a movement kind's group");
        assert_eq!(group.members().len(), count, "the same members");
        group
    }

    /// The active group of an order's kept members (`BuildFromSelection_005dd18b`, then the
    /// filter's `RemoveUnit`s), with the selection's formation object
    /// (`EEGroup::SetFormation`). It lasts after the order (`crate::active_groups`): its members
    /// claim their standing points in it (`crate::group_claims`), so two citizens sent to one
    /// mine stand on two sides of it.
    pub(crate) fn order_group(&mut self, player: u8, members: &[u32]) -> Option<u16> {
        let object = self.moves.formations.of_selection(usize::from(player));
        let slot = self.group_build(player, members);
        if let Some(slot) = slot {
            self.moves.formations.groups[usize::from(slot - 1)] = object;
            assert!(self.moves.groups.slots[usize::from(slot - 1)].count > 0, "a live group");
        }
        assert!(members.len() <= MEMBERS_MAX, "a bounded group");
        slot
    }

    /// The plain order of member `index` of order `order` with the message's fields; the
    /// member stays in the group it is in, the order's.
    pub(crate) fn dispatch_member(
        &mut self,
        (command, order): (Command, u8),
        index: u32,
        (a, b): (u32, u32),
    ) {
        let id = self.units()[crate::map::index(index)].id;
        let Some(plain) = crate::group_move::member(order, id, (a, b)) else { return };
        // Every branch but the heal's passes over a member that takes no commands (5dd8a0 and
        // its like), though it was counted in the group and its draw.
        if order != HEAL && self.units()[crate::map::index(index)].deaf {
            return;
        }
        // Airplanes, the Airport, carriers, priests and gatherers already at the resource take
        // `DispatchGoal`'s own branches (`crate::air_dispatch`, `crate::dispatch_goal`).
        if self.dispatch_air(command.player, order, index, (a, b)) {
            return;
        }
        assert!(!matches!(plain, Action::Member { .. }), "one level");
        let plain = plain.queued().unwrap_or((plain, false));
        assert_eq!(plain.0.ordered_unit(), Some(id), "the member's own order");
        self.apply_plain(command.player, plain);
    }

    /// The acknowledgement's draw for a group of `count` members (`FUN_005531c2(0, n − 1)`),
    /// none for an empty one; how many draws (0 or 1).
    fn acknowledge_group(&mut self, count: usize) -> u32 {
        if count == 0 {
            return 0;
        }
        let high = u32::try_from(count - 1).expect("a bounded group");
        let drawn = self.random_integer(0, high);
        assert!(drawn <= high, "a member drawn");
        assert!(count <= MEMBERS_MAX, "a bounded group");
        1
    }

    /// Whether unit `index` takes commands (`+0x335`: the port's scripted units, but for an
    /// airplane landing or bombing, [`crate::units::Unit::deaf`]) with hit points.
    pub(crate) fn commanded(&self, index: u32) -> bool {
        let unit = self.units()[crate::map::index(index)];
        let commanded = unit.action != 0 && unit.hit_points >= 1 && !unit.deaf;
        assert!(!commanded || unit.alive || unit.hit_points >= 1, "a living member");
        commanded
    }

    /// `FUN_005dee09`: the members that take commands, with hit points, and speed (stats
    /// `+0xac` other than 0) or object 0x42.
    fn moves(&self, index: u32) -> bool {
        let unit = self.units()[crate::map::index(index)];
        let still = self.top_speed_of(&unit) == 0.0 && unit.class != STAYS;
        let moves = self.commanded(index) && !still;
        assert!(!moves || unit.hit_points >= 1, "a mover lives");
        moves
    }

    /// The split-off movers of an order at `tile` walk there as one group (`8000`), a group of
    /// their own with the selection's formation object (`EEGroup::SetFormation` of the order's
    /// `+0x34`): the location goal at `point` (height 0), facing required, no engaging, the yaw
    /// from the first mover to the tile's centre, the order's shift flag; then their draw.
    /// Returns how many draws.
    fn move_split_off(&mut self, player: u8, movers: &mut Group, aim: Aim, shift: bool) -> u32 {
        if movers.count == 0 {
            return 0;
        }
        let formation = self.selection_formation(player);
        let object = self.moves.formations.of_selection(usize::from(player));
        self.walk_apart(player, movers, aim, (shift, formation, object))
    }

    /// [`World::move_split_off`] for a trigger's group (`OrderObjectToObject_005b1f5b`), which
    /// is made with a short line of its own and no shift flag.
    pub(crate) fn walk_split_off(&mut self, player: u8, movers: &mut Group, aim: Aim) -> u32 {
        if movers.count == 0 {
            return 0;
        }
        let line = self.moves.formations.own_line();
        let draws = self.walk_apart(player, movers, aim, (false, SHORT_LINE, line));
        assert!(draws <= 1, "one group");
        assert!(movers.count <= MEMBERS_MAX, "a bounded group");
        draws
    }

    /// The walk of [`World::move_split_off`]'s movers, at least one, with the shift flag, the
    /// formation and its object.
    fn walk_apart(
        &mut self,
        player: u8,
        movers: &mut Group,
        (tile, point): Aim,
        (shift, formation, object): (bool, u8, u16),
    ) -> u32 {
        let [first_x, first_y, _] = self.place_seen(movers.units[0]);
        let centre = (tile.0 + 0.5, tile.1 + 0.5);
        let yaw = crate::scalar::atan2(-(centre.0 - first_x), centre.1 - first_y);
        let mut settings = u16::from(formation) | FACING_REQUIRED;
        if shift {
            settings |= u16::from(QUEUED);
        }
        let count = movers.count;
        if let Some(slot) = self.group_build(player, movers.members()) {
            self.moves.formations.groups[usize::from(slot - 1)] = object;
        }
        let left = self.issue_move_goals(
            player,
            &mut movers.units[..count],
            [point.0, point.1, 0.0],
            (yaw, settings),
        );
        assert!(left <= count, "the move keeps some of its members");
        assert!(yaw.is_finite(), "a facing");
        self.acknowledge_group(left)
    }
}

/// A target's tile (`fild` of its `+0x1c` and `+0x20`) and the point the split-off movers walk
/// to.
pub(crate) type Aim = ((f32, f32), (f32, f32));

/// A tile's whole numbers as floats (`fild`).
#[allow(clippy::cast_precision_loss, reason = "a tile of a map 512 wide")]
pub(crate) fn as_floats(tile: (u32, u32)) -> (f32, f32) {
    assert!(tile.0 < 512 && tile.1 < 512, "a tile of the grid");
    (tile.0 as f32, tile.1 as f32)
}

impl World<'_> {
    /// Where those that cannot attack `target` walk (005de6ac..005de6dc, 005de711..005de732):
    /// its tile's low corner. A target inside an airport, a transport or a garrison is off the
    /// map, its tile (-10000, -10000) (`TakeUnitOffMap_005ef8a8`), and they set out for there:
    /// NeoEE's helicopter in fleet game 212, sent at an airplane that had landed, flew straight
    /// for the map's edge that way.
    pub(crate) fn attack_aim(&self, target: &crate::units::Unit) -> Aim {
        let tile = if target.held {
            (crate::missiles::OFF_MAP, crate::missiles::OFF_MAP)
        } else {
            as_floats(self.anchor_tile(target))
        };
        assert!(target.held || tile.0 >= 0.0, "on the grid");
        assert!(tile.0.is_finite() && tile.1.is_finite(), "a tile");
        (tile, tile)
    }

    /// `EEMAttackUnit::Execute` (004b3958) on target `target`, with the shift flag `shift`:
    /// nothing without a target with hit points; else for each kind's group, the first filter
    /// (`FUN_005de49c`), the split (`FUN_005de545`), the movers' walk and draw, then, with
    /// attackers left, their draw and their attacks. The target may be a patrol point, an object
    /// like any other to `LookUpObjectById_0053b889` (an order on a unit deleted since names
    /// whatever took its id): no unit may attack its family (`dbfamily` 1), so those that would
    /// be split off walk to it (NeoEE, fleet game 217, tick 4330).
    fn execute_attack(
        &mut self,
        command: Command,
        (listed, leader): (&[u32], u32),
        (target, shift): (u32, u32),
    ) -> u32 {
        let mut draws = 0;
        let player = command.player;
        let point = self.path_point(target).and_then(|_| self.selection_unit(target));
        let Some(aimed) = self.look_up(target).copied().or(point) else { return 0 };
        if aimed.hit_points < 1 {
            return 0;
        }
        let aim = self.attack_aim(&aimed);
        let part = self.attacked_part(leader, &aimed);
        for kind in 1..=4 {
            let group = self.sorted_group(player, listed, kind);
            if group.count == 0 {
                continue;
            }
            let (kept, mut movers) = self.split_attack(&group, &aimed);
            draws += self.move_split_off(player, &mut movers, aim, shift != 0);
            let slot = self.order_group(player, kept.members());
            let drew = self.acknowledge_group(kept.count);
            draws += drew;
            if drew == 1 {
                self.group_attack_goal_made(leader, aimed.id);
                self.dispatch_group((slot, kept.members()), (command, ATTACK), (part, shift));
            }
        }
        assert!(listed.len() <= MEMBERS_MAX, "a bounded selection");
        assert!(aimed.hit_points >= 1, "a living target");
        draws
    }

    /// The unit an attack order on `aimed` goes at (`EEUGAttackUnit`'s constructor 0060ad45, made
    /// once for the group with the selection's first unit, `leader`; each member takes a copy):
    /// for the head of a chain, a gate's, the part nearest the leader that is no open door
    /// ([`World::pick_gate_part`]), unless a priest leads; else `aimed` itself.
    pub(crate) fn attacked_part(&self, leader: u32, aimed: &crate::units::Unit) -> u32 {
        let (Some(from), Some(at)) = (self.index_of(leader), self.index_of(aimed.id)) else {
            return aimed.id;
        };
        let heads = self.chain_head(at) == at && self.chain_next(at).is_some();
        let priest =
            PRIESTS.contains(&self.class_of(&self.units()[crate::map::index(from)]).unit_class);
        if !heads || priest {
            return aimed.id;
        }
        let picked = self.pick_gate_part(from, at).unwrap_or(at);
        assert!(self.chain_holds(at, picked), "a part of the chain");
        // A gate at the head of the selection may be sent at itself: `PickGateChainPart_006311a8`
        // never tests its parts against the attacker.
        assert!(picked < self.unit_count, "a unit of the table");
        self.units()[crate::map::index(picked)].id
    }

    /// `FUN_005de49c` then `FUN_005de545` on `group` against `target`: the members kept to
    /// attack and those split off to walk to it (already filtered by `FUN_005dee09`).
    pub(crate) fn split_attack(
        &self,
        group: &Group,
        target: &crate::units::Unit,
    ) -> (Group, Group) {
        let (mut kept, mut movers) = (Group::EMPTY, Group::EMPTY);
        for &index in group.members() {
            let unit = self.units()[crate::map::index(index)];
            let class = self.class_of(&unit);
            let priest = PRIESTS.contains(&class.unit_class);
            let armed = class.attack != 0.0
                || class.air_traffic_kind != 0
                || UNARMED_ATTACKERS.contains(&unit.class)
                || priest;
            if !self.commanded(index) || unit.foundation || !armed {
                continue;
            }
            // Sight shorter than range (`fcompp`, unordered counting as shorter).
            let sight = class.line_of_sight.partial_cmp(&class.range);
            let far = !matches!(sight, Some(Ordering::Greater | Ordering::Equal));
            let able = unit.class == STAYS
                || class.unit_kind == CARRIER_KIND
                || self.may_attack(unit.id, target.id)
                || (priest && self.convertible(&unit, target));
            let seen =
                !far || crate::triggers::conditions::visible_to(self, target, unit.owner, true);
            if able && seen {
                kept.push(index);
            } else if !priest && !far && self.moves(index) {
                movers.push(index);
            }
        }
        assert!(kept.count + movers.count <= group.count, "a split of the group");
        assert!(kept.members().iter().all(|i| !movers.members().contains(i)), "apart");
        (kept, movers)
    }

    /// `EEMGatherResource::Execute` (004b6cbe) on `target`: nothing without a target with
    /// something left; else one group of the selection split (`FUN_005de859`): the citizens
    /// and fishing boats taking commands gather; the rest with hit points and speed hunt a
    /// hunted animal they may attack, or else walk to it, each group drawing after its goals.
    fn execute_gather(
        &mut self,
        command: Command,
        listed: &[u32],
        (target, shift): (u32, u32),
    ) -> u32 {
        let mut draws = 0;
        let player = command.player;
        let Some(aimed) = self.look_up(target).copied() else { return 0 };
        if aimed.amount == 0 {
            return 0;
        }
        let group = self.listed_group(player, listed, 0);
        let hunted = self.class_of(&aimed).family == HUNTED_FAMILY;
        let (mut gatherers, mut hunters, mut movers) = (Group::EMPTY, Group::EMPTY, Group::EMPTY);
        for &index in group.members() {
            let unit = self.units()[crate::map::index(index)];
            let speed = self.top_speed_of(&unit);
            if self.commanded(index) && WORKERS.contains(&self.class_of(&unit).unit_class) {
                gatherers.push(index);
            } else if unit.hit_points > 0 && speed > 0.0 {
                if hunted && self.may_attack(unit.id, aimed.id) {
                    hunters.push(index);
                } else {
                    movers.push(index);
                }
            }
        }
        let tile = as_floats(self.anchor_tile(&aimed));
        let point = (tile.0 + 0.5, tile.1 + 0.5);
        draws += self.move_split_off(player, &mut movers, (tile, point), shift != 0);
        // The hunters' group is made with a short line of its own (005de859).
        let slot = self.group_build(player, hunters.members());
        if let Some(slot) = slot {
            self.moves.formations.groups[usize::from(slot - 1)] = self.moves.formations.own_line();
        }
        // The hunters' goal is the attack's (`EEUGAttackUnit`, 2001) with the group's shift.
        let fields = (target, shift);
        let left = self.dispatch_group((slot, hunters.members()), (command, ATTACK), fields);
        draws += self.acknowledge_group(left);
        let slot = self.order_group(player, gatherers.members());
        let left = self.dispatch_group((slot, gatherers.members()), (command, GATHER), fields);
        draws += self.acknowledge_group(left);
        assert!(gatherers.count + hunters.count + movers.count <= group.count, "a split");
        assert!(aimed.amount > 0, "something to gather");
        draws
    }

    /// `EEMRepairUnit::Execute` (004bb27c) on `building`: nothing without it; else one group
    /// split as drop off splits it (`SplitOffOtherUnitsToMoveToTile_005deb70`): the movers
    /// walk to the building and draw, then the citizens and fishing boats left take it into
    /// their build queues and draw.
    fn execute_repair(
        &mut self,
        command: Command,
        listed: &[u32],
        (building, shift): (u32, u32),
    ) -> u32 {
        let mut draws = 0;
        let player = command.player;
        let Some(site) = self.look_up(building).copied() else { return 0 };
        let group = self.listed_group(player, listed, 0);
        let tile = self.anchor_tile(&site);
        let (builders, mut movers, point) = self.split_workers(&group, tile);
        // The movers' walk never appends: `FUN_005deb70` takes its flag from the group's `+0xb5`,
        // which the repair's fresh group (`FUN_005db37c`) clears and 004bb27c, unlike attack
        // (004b3958) and gather (004b6cbe), never sets from the message's Shift.
        draws += self.move_split_off(player, &mut movers, (as_floats(tile), point), false);
        self.order_group(player, builders.members());
        for &index in builders.members() {
            // With Shift the site goes to the back of the build queue and nothing else changes
            // (004bb38d..004bb39b, `AppendToBuildQueue_005e8b19`); without, every one of them
            // starts again with the site first (`PutSiteFirstInBuildQueue_005e8a3b`, then Idle,
            // 004bb3a2..004bb3b9). Neither tests the site, which Idle's own conditions drop when
            // it needs no work.
            if shift != 0 {
                self.append_site(index, building);
            } else {
                self.drop_errand(player, self.units()[crate::map::index(index)].id);
                self.set_pace(player, self.units()[crate::map::index(index)].id, 0);
                self.order_site(index, building, true);
            }
        }
        self.group_restore(player, builders.members(), shift == 0);
        draws += self.acknowledge_group(builders.count);
        assert!(builders.count + movers.count <= group.count, "a split");
        assert!(site.id == building, "the building asked for");
        draws
    }

    /// `SplitOffOtherUnitsToMoveToTile_005deb70` on `group` at the building's tile `tile`: the
    /// citizens and fishing boats that take commands stay; the rest leave, and those with hit
    /// points and speed (stats `+0xac` above 0.0) walk to the point returned: the tile's
    /// corner, or what stands there the last mover's nearest footprint tile's
    /// ([`World::mover_point`]).
    pub(crate) fn split_workers(
        &self,
        group: &Group,
        tile: (u32, u32),
    ) -> (Group, Group, (f32, f32)) {
        let (mut workers, mut movers) = (Group::EMPTY, Group::EMPTY);
        #[allow(clippy::cast_precision_loss, reason = "`fild` of a tile")]
        let mut point = (tile.0 as f32, tile.1 as f32);
        for &index in group.members() {
            let unit = self.units()[crate::map::index(index)];
            if self.commanded(index) && WORKERS.contains(&self.class_of(&unit).unit_class) {
                workers.push(index);
            } else if unit.hit_points > 0 && self.top_speed_of(&unit) > 0.0 {
                point = self.mover_point(&unit, tile);
                movers.push(index);
            }
        }
        assert!(workers.count + movers.count <= group.count, "a split of the group");
        assert!(point.0 >= 0.0 && point.1 >= 0.0, "a corner on the map");
        (workers, movers, point)
    }

    /// `EEMDropoffResource::Execute` (004b586f) at `building`: nothing without it; else one
    /// group split as repair splits it: the movers walk to the building and draw, then the
    /// citizens and fishing boats left take the drop-off (`DispatchGoal`'s 0xfab case,
    /// `World::order_drop_off`) and draw. The message carries no shift flag.
    fn execute_drop_off(&mut self, command: Command, listed: &[u32], building: u32) -> u32 {
        let player = command.player;
        let Some(site) = self.look_up(building).copied() else { return 0 };
        let group = self.listed_group(player, listed, 0);
        let tile = self.anchor_tile(&site);
        let (carriers, mut movers, point) = self.split_workers(&group, tile);
        let mut draws = self.move_split_off(player, &mut movers, (as_floats(tile), point), false);
        let slot = self.order_group(player, carriers.members());
        let group = (slot, carriers.members());
        let left = self.dispatch_group(group, (command, DROP_OFF), (building, 0));
        draws += self.acknowledge_group(left);
        assert!(draws <= 2, "the movers' and the drop-off's");
        assert!(site.id == building, "the building asked for");
        draws
    }
}

impl World<'_> {
    /// Explore (004b6202) and heal (004b74e0): for each kind's group, its members' orders,
    /// then the draw. Explore keeps the movers (`FUN_005dee09`); heal needs its target found
    /// and keeps every member.
    fn execute_per_kind(&mut self, command: Command, listed: &[u32], fields: (u32, u32)) -> u32 {
        let mut draws = 0;
        let Action::Member { order, .. } = command.action else { unreachable!("a member") };
        if order == HEAL && self.look_up(fields.0).is_none() {
            return 0;
        }
        for kind in 1..=4 {
            let group = self.sorted_group(command.player, listed, kind);
            let mut kept = Group::EMPTY;
            for &index in group.members() {
                if order == HEAL || self.moves(index) {
                    kept.push(index);
                }
            }
            let slot = self.order_group(command.player, kept.members());
            let left = self.dispatch_group((slot, kept.members()), (command, order), fields);
            draws += self.acknowledge_group(left);
        }
        assert!(order == EXPLORE || order == HEAL, "explore or heal");
        assert!(listed.len() <= MEMBERS_MAX, "a bounded selection");
        draws
    }

    /// `EEMAttackGround::Execute` (004b35b1) at the tile `(x, y)`: for each kind's group, the
    /// members of a class that may attack the ground (`FUN_005de7cb`, `class+0x5f6`); with any
    /// left, their draw, then their goals (group action 2002), then the rings.
    fn execute_attack_ground(
        &mut self,
        command: Command,
        listed: &[u32],
        (x, y): (u32, u32),
    ) -> u32 {
        let mut draws = 0;
        let formation = self.selection_formation(command.player);
        for kind in 1..=4 {
            let group = self.listed_group(command.player, listed, kind);
            let mut kept = Group::EMPTY;
            for &index in group.members() {
                let unit = self.units()[crate::map::index(index)];
                if self.class_of(&unit).can_attack_ground {
                    kept.push(index);
                }
            }
            let slot = self.order_group(command.player, kept.members());
            let drew = self.acknowledge_group(kept.count);
            draws += drew;
            if drew == 0 {
                continue;
            }
            self.dispatch_group((slot, kept.members()), (command, ATTACK_GROUND), (x, y));
            let order = crate::order_markers::Order {
                record: crate::order_markers::ATTACK,
                target: None,
                player: command.player,
                queue: 0,
            };
            self.show_order_markers(kept.members(), formation, order);
        }
        assert!(draws <= 4, "one a kind");
        assert!(listed.len() <= MEMBERS_MAX, "a bounded selection");
        draws
    }

    /// `EEMAddPatrolPoint::Execute` (004b2f61) at `tile`:
    /// - nothing selected: a group of the player's own with the point;
    /// - led by a patrol point: the new point right after it, in its group
    ///   (`InsertPointAfter_005528d3`);
    /// - led by a unit that patrols (its goal `+0x1f0`): the point at the end of that goal's
    ///   group;
    /// - else, for each kind's group with members, one new patrol group with the point (made
    ///   even when the filters `FUN_005dee09` and `FUN_005de44a` leave nobody), which the
    ///   movers that are not citizens or fishing boats patrol, and then their draw. The kind's
    ///   group is built of all its units first (`BuildFromSelection_005dd18b`), so those the
    ///   filters drop have left the group they moved in too (`+0x1c8`).
    ///
    /// Only the last draws for an acknowledgement; every point made draws its own three.
    fn execute_add_patrol_point(
        &mut self,
        command: Command,
        (listed, leader): (&[u32], Option<u32>),
        (x, y): (u32, u32),
    ) -> u32 {
        let player = command.player;
        let (Ok(x), Ok(y)) = (u16::try_from(x), u16::try_from(y)) else { return 0 };
        let tile = (x, y);
        if !self.on_side(tile) {
            return 0;
        }
        let Some(first) = leader.and_then(|id| self.selection_unit(id)) else {
            if let Some(slot) = self.new_patrol_group(player) {
                assert!(self.put_patrol_point((player, slot), tile, None), "an empty group");
            }
            return 0;
        };
        if first.class == PATH_POINT {
            if let Some((slot, at)) = self.point_place(first.id) {
                assert!(self.put_patrol_point((player, slot), tile, Some(at)), "on the map");
            }
            return 0;
        }
        if let Target::Patrol { group, .. } = first.goal.target {
            assert!(self.put_patrol_point((player, group), tile, None), "on the map");
            return 0;
        }
        let mut draws = 0;
        for kind in 1..=4 {
            let group = self.listed_group(player, listed, kind);
            if group.count == 0 {
                continue;
            }
            let mut kept = Group::EMPTY;
            for &index in group.members() {
                self.group_leave(index);
                let unit = self.units()[crate::map::index(index)];
                if self.moves(index) && !WORKERS.contains(&self.class_of(&unit).unit_class) {
                    kept.push(index);
                }
            }
            let Some(slot) = self.new_patrol_group(player) else { continue };
            assert!(self.put_patrol_point((player, slot), tile, None), "an empty group");
            draws += self.patrol_members(player, &kept, (slot, None));
        }
        assert!(draws <= 4, "one a kind");
        assert!(listed.len() <= MEMBERS_MAX, "a bounded selection");
        draws
    }

    /// `DispatchGoal` (005dd463) of one patrol goal, on group `slot` from point `from`, to the
    /// members of `kept` (`World::dispatch_patrol`), then the group's draw.
    fn patrol_members(&mut self, player: u8, kept: &Group, (slot, from): (u8, Option<u16>)) -> u32 {
        let group = self.order_group(player, kept.members());
        let left = self.walk_group((group, kept.members()), |world, index| {
            if world.units()[crate::map::index(index)].action != 0 {
                world.dispatch_patrol(index, slot, from);
            }
        });
        assert!(self.patrol_group(slot).is_some(), "a live group");
        assert!(left <= kept.count, "members only leave");
        self.acknowledge_group(left)
    }

    /// The group slot and the place in it of patrol point `id`, a town's group taking its slot.
    pub(crate) fn point_place(&mut self, id: u32) -> Option<(u8, u16)> {
        let slot = self.point_group(id)?;
        let at = self.patrols.points(slot).iter().position(|p| p.id == id)?;
        assert!(at < crate::patrol::POINTS_MAX, "a point of the group");
        assert!(self.patrols[usize::from(slot)].live, "a live group");
        Some((slot, u16::try_from(at).expect("under POINTS_MAX")))
    }

    /// `EEMPatrol::Execute` (004ba255) on point `target`. With −1 (the Patrol button) the point
    /// is the one nearest the leader (`NearestPatrolPoint_005526e3`) of the group of the
    /// leader's town (`FindUnitTown_005ecb95`, its `+0x6c`), and nothing happens when the town
    /// has none. A leader that is itself a patrol point gets a point at that point's tile at the
    /// end of its own group, without an acknowledgement. Otherwise the selection sorts, and for
    /// each kind's group the movers (`FUN_005dee09`) patrol the point's group (`+0x1c4`)
    /// starting from that point, the same for every member, and the group draws.
    fn execute_patrol(
        &mut self,
        command: Command,
        units: &[u32],
        (leader, target): (u32, u32),
    ) -> u32 {
        let player = command.player;
        let Some(first) = self.selection_unit(leader) else { return 0 };
        let aimed = if target == u32::MAX {
            self.nearest_town_point(&first)
        } else {
            self.point_place(target)
        };
        let Some((slot, from)) = aimed else { return 0 };
        if first.class == PATH_POINT {
            let tile = self.patrols.points(slot)[usize::from(from)].tile;
            if let Some((own, _)) = self.point_place(leader) {
                assert!(self.put_patrol_point((player, own), tile, None), "on the map");
            }
            return 0;
        }
        // `BuildFromSelection_005dd18b` with `param_3` 0 sorts the selection when dirty.
        self.sort_for(player, MOVE, u32::MAX);
        let mut ordered = [0u32; MEMBERS_MAX];
        let (count, _) = self.selection_listed(player, units, &mut ordered, false);
        let mut draws = 0;
        for kind in 1..=4 {
            let group = self.listed_group(player, &ordered[..count], kind);
            let mut kept = Group::EMPTY;
            for &index in group.members() {
                if self.moves(index) {
                    kept.push(index);
                }
            }
            draws += self.patrol_members(player, &kept, (slot, Some(from)));
        }
        assert!(draws <= 4, "one a kind");
        assert!(count <= units.len(), "only listed units");
        draws
    }

    /// The patrol group of the town `unit` is in or nearest to, and the group's point nearest
    /// the unit: what the Patrol button's −1 stands for.
    #[allow(clippy::large_stack_arrays, reason = "one town's points, on the way")]
    fn nearest_town_point(&mut self, unit: &crate::units::Unit) -> Option<(u8, u16)> {
        if unit.owner == 0 {
            return None;
        }
        let (x, y) = unit.tile();
        let wide = |at: u32| i32::try_from(at).unwrap_or(i32::MAX);
        let mut points = [crate::patrol::Point::FREE; crate::town_list::VERTICES_MAX];
        let group = self.town_group_of(unit.owner, (wide(x), wide(y)), &mut points)?;
        let slot = self.town_group_slot(group, &points[..usize::from(group.count)])?;
        let nearest = crate::patrol::nearest(self.patrols.points(slot), (x, y));
        assert!(self.patrols[usize::from(slot)].town, "a town's group");
        assert!(nearest < self.patrols[usize::from(slot)].count, "a point of it");
        Some((slot, nearest))
    }

    /// `EEMSmartFarmers::Execute` (004be8b4) on `granary`: one group of the citizens and
    /// fishing boats taking commands (`FUN_005de807`); with any, the free farms listed once,
    /// each member's farm in the selection's order, then one draw. The members ask for their
    /// paths as one company, so none pays to pass another still at rest (`DefaultUnitMoveCost`
    /// 0041cfff), though the order finishes the group as it ends (004bec4d).
    fn execute_smart_farmers(&mut self, command: Command, listed: &[u32], granary: u32) -> u32 {
        let mut draws = 0;
        if self.look_up(granary).is_none() {
            return 0;
        }
        let group = self.listed_group(command.player, listed, 0);
        let mut farmers = Group::EMPTY;
        for &index in group.members() {
            let unit = self.units()[crate::map::index(index)];
            if self.commanded(index) && WORKERS.contains(&self.class_of(&unit).unit_class) {
                farmers.push(index);
            }
        }
        let slot = self.order_group(command.player, farmers.members());
        for (at, &index) in farmers.members().iter().enumerate() {
            let unit = self.units()[crate::map::index(index)].id;
            let action = Action::SmartFarmers { unit, granary, first: at == 0 };
            self.apply_plain(command.player, (action, false));
        }
        draws += self.acknowledge_group(farmers.count);
        // A member may have left it (its entry's Idle), the last one ending it.
        let live = slot.filter(|slot| self.moves.groups.slots[usize::from(slot - 1)].count > 0);
        if let Some(slot) = live {
            self.group_finish(slot);
        }
        assert!(farmers.count <= group.count, "a filter");
        assert!(listed.len() <= MEMBERS_MAX, "a bounded selection");
        draws
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::group_move::{FIRST, LAST};
    use crate::world::tests::Fixture;

    /// Class 2 as a helicopter (unit class 7, movement kind 1), else the fixture's fighter.
    fn helicopters(fixture: &mut Fixture) {
        fixture.classes[2].unit_class = 7;
    }

    /// Class 2 as a citizen (unit class 6).
    fn citizens(fixture: &mut Fixture) {
        fixture.classes[2].unit_class = 6;
    }

    /// Runs order `order` on `units` of player 1 with fields `fields` as its last member
    /// does: the acknowledgement's draws `Execute` made, and every draw the generator took
    /// (the plain orders' own included).
    fn run(world: &mut World<'_>, order: u8, units: &[u32], fields: (u32, u32)) -> (u32, u32) {
        let last = *units.last().expect("a member");
        let action = Action::Member { order, unit: last, a: fields.0, b: fields.1, marks: LAST };
        let command = Command { tick: world.tick(), player: 1, sequence: 0, action };
        let before = world.random_state();
        let acknowledged = world.execute_listed(command, units, fields);
        (acknowledged, draws_since(world, before))
    }

    /// The draws the generator took since it was at `before`.
    fn draws_since(world: &World<'_>, before: u32) -> u32 {
        let mut probe = rts_engine::random::Random::with_state(before);
        let count = (0..512).find(|_| {
            let reached = probe.state() == world.random_state();
            probe.next_in_series();
            reached
        });
        count.expect("a bounded number of draws")
    }

    /// A trigger's freeze (`FreezeObject_005af0bb`, 005af247 to 005af257) clears `+0x335` with
    /// the frozen flag, so `DispatchGoal` (005dd463, each branch's first test) and
    /// `KeepMobileUnitsInGroup` (005dee22) pass the unit over; its thaw sets it. A calamity's
    /// (`SetUnitFrozen_005f01cf` alone, Teleport's 004ac190) leaves it, and the unit takes the
    /// order's goal though it cannot act on it.
    #[test]
    fn a_unit_a_trigger_froze_takes_no_group_order() {
        crate::behavior::tests::with_script_and(
            0,
            |_| {},
            |world| {
                let by_trigger = world.spawn(1, 1, 4.5, 5.5, None).unwrap();
                let by_calamity = world.spawn(1, 1, 5.5, 5.5, None).unwrap();
                let units = [by_trigger, by_calamity];
                world.step();
                let [first, second] = units.map(|u| world.index_of(u).unwrap());
                world.freeze(first, true);
                world.set_frozen(second, true);
                run(world, EXPLORE, &units, (0, 0));
                let goals = |world: &World<'_>| {
                    units.map(|u| world.unit(u).unwrap().order_goal().is_some())
                };
                assert_eq!(goals(world), [false, true], "the trigger's is passed over");
                world.freeze(first, false);
                run(world, EXPLORE, &units, (0, 0));
                assert_eq!(goals(world), [true, true], "thawed, it takes it");
            },
        );
    }

    /// Attack unit (004b3958, `FUN_005de545`): one draw per movement kind with attackers, so
    /// two for fighters and a helicopter, none on a dead target; and every other draw is the
    /// plain attacks' own, as a twin world giving the same attacks one by one shows.
    #[test]
    fn an_attack_draws_once_for_each_kind_s_attackers() {
        let scene = |world: &mut World<'_>| {
            let target = world.spawn(0, 1, 6.5, 6.5, None).unwrap();
            let fighters = [world.spawn(1, 1, 4.5, 5.5, None).unwrap()];
            let helicopter = world.spawn(1, 2, 5.5, 4.5, None).unwrap();
            (target, [fighters[0], helicopter])
        };
        crate::behavior::tests::with_script_and(0, helicopters, |world| {
            let (target, units) = scene(world);
            world.step();
            assert_eq!(run(world, ATTACK, &units, (target, 0)).0, 2, "air, then land");
            let dead = world.spawn(0, 1, 7.5, 6.5, None).unwrap();
            let index = world.index_of(dead).unwrap();
            world.unit_mut(index).hit_points = 0;
            assert_eq!(run(world, ATTACK, &units, (dead, 0)), (0, 0), "no living target");
        });
        // The twin: the plain attacks alone, in the groups' order (air first).
        let mut plain = 0;
        crate::behavior::tests::with_script_and(0, helicopters, |world| {
            let (target, units) = scene(world);
            world.step();
            let before = world.random_state();
            for unit in [units[1], units[0]] {
                let action = Action::Attack { unit, target };
                world.apply(Command { tick: world.tick(), player: 1, sequence: 0, action });
            }
            plain = draws_since(world, before);
        });
        crate::behavior::tests::with_script_and(0, helicopters, |world| {
            let (target, units) = scene(world);
            world.step();
            assert_eq!(run(world, ATTACK, &units, (target, 0)), (2, plain + 2), "two more");
        });
    }

    /// A person's attack leaves one attack goal counted for each kind's group (004b3aa9), its
    /// own, after every member's copy has ended (`DispatchGoal` 005ddd9d takes its attacker
    /// away): fighters and a helicopter leave two, and the person stays at war. The target's
    /// crowding stays 0, a person's goals never counting there.
    #[test]
    fn an_attack_leaves_each_group_s_goal_counted() {
        crate::behavior::tests::with_script_and(0, helicopters, |world| {
            let target = world.spawn(0, 1, 6.5, 6.5, None).unwrap();
            let fighter = world.spawn(1, 1, 4.5, 5.5, None).unwrap();
            let helicopter = world.spawn(1, 2, 5.5, 4.5, None).unwrap();
            world.step();
            for id in [fighter, helicopter] {
                world.clear_goals(world.index_of(id).unwrap());
            }
            let before = world.war(1).attack_goals;
            run(world, ATTACK, &[fighter, helicopter], (target, 0));
            assert_eq!(world.war(1).attack_goals - before, 4, "two groups' and two copies");
            for id in [fighter, helicopter] {
                world.clear_goals(world.index_of(id).unwrap());
            }
            let war = world.war(1);
            assert_eq!((war.state, war.attack_goals - before), (crate::war::AT_WAR, 2), "stay");
            assert_eq!(world.unit(target).unwrap().crowding, 0, "a person crowds nothing");
        });
    }

    /// The attack's first filter (`FUN_005de49c`): a member with no attack, no air traffic
    /// kind, not a priest and none of the four objects leaves, so its kind draws nothing.
    #[test]
    fn an_attack_leaves_the_unarmed_out() {
        let unarmed = |fixture: &mut Fixture| {
            helicopters(fixture);
            fixture.classes[2].attack = 0.0;
        };
        crate::behavior::tests::with_script_and(0, unarmed, |world| {
            let target = world.spawn(0, 1, 6.5, 6.5, None).unwrap();
            let fighter = world.spawn(1, 1, 4.5, 5.5, None).unwrap();
            let helicopter = world.spawn(1, 2, 5.5, 4.5, None).unwrap();
            world.step();
            assert_eq!(run(world, ATTACK, &[fighter, helicopter], (target, 1)).0, 1, "land");
            assert_eq!(run(world, ATTACK, &[helicopter], (target, 0)).0, 0, "none armed");
        });
    }

    /// Every order on the selection builds an active group that outlasts it
    /// (`BuildFromSelection_005dd18b`): the gatherers' is one, a repair makes them another, in
    /// the builders' order, and the movers split off walk in their own. A gather by one of them
    /// takes that one out.
    #[test]
    fn an_order_keeps_its_members_in_a_group() {
        crate::behavior::tests::with_script_and(0, citizens, |world| {
            let tree = world.spawn(0, 3, 6.5, 6.5, None).unwrap();
            let site = world.spawn(1, 4, 7.5, 7.5, None).unwrap();
            let first = world.spawn(1, 2, 4.5, 5.5, None).unwrap();
            let second = world.spawn(1, 2, 3.5, 5.5, None).unwrap();
            let fighter = world.spawn(1, 1, 5.5, 4.5, None).unwrap();
            world.step();
            let group = |world: &World<'_>, id: u32| world.unit(id).unwrap().group;
            run(world, GATHER, &[first, second, fighter], (tree, 0));
            let gathering = group(world, first);
            assert_ne!(gathering, 0, "a group");
            assert_eq!(group(world, second), gathering, "both gatherers in it");
            let walking = group(world, fighter);
            assert!(walking != 0 && walking != gathering, "the walker in its own");
            run(world, REPAIR, &[second, first], (site, 0));
            let building = group(world, first);
            assert!(building != 0 && group(world, second) == building, "put back in one");
            let ranks = [first, second].map(|id| world.unit(id).unwrap().group_rank);
            assert_eq!(ranks, [0, 1], "in the selection's order");
            run(world, GATHER, &[first], (tree, 0));
            assert_ne!(group(world, first), building, "out of the builders'");
            assert_eq!(group(world, second), building, "which goes on");
        });
    }

    /// Gather (004b6cbe, `FUN_005de859`): the citizens gather and draw once; a fighter is
    /// split off to walk to (or hunt) the resource and draws once more; nothing when nothing
    /// is left to gather.
    #[test]
    fn a_gather_draws_for_its_gatherers_and_its_split_off_members() {
        crate::behavior::tests::with_script_and(0, citizens, |world| {
            let tree = world.spawn(0, 3, 6.5, 6.5, None).unwrap();
            let citizen = world.spawn(1, 2, 4.5, 5.5, None).unwrap();
            let fighter = world.spawn(1, 1, 5.5, 4.5, None).unwrap();
            world.step();
            assert_eq!(run(world, GATHER, &[citizen], (tree, 0)).0, 1, "the gatherers");
            assert_eq!(run(world, GATHER, &[citizen, fighter], (tree, 0)).0, 2, "and movers");
            assert_eq!(run(world, GATHER, &[fighter], (tree, 1)).0, 1, "the movers alone");
            let index = world.index_of(tree).unwrap();
            world.unit_mut(index).amount = 0;
            assert_eq!(run(world, GATHER, &[citizen, fighter], (tree, 0)), (0, 0), "spent");
        });
    }

    /// The run sorts the selection where `Execute` does (`BuildFromSelection_005dd18b`): a
    /// gather on a resource with stock leaves a dirty selection sorted, with no
    /// `Action::SortSelection` ahead of it; an attack, whose `Execute` does not sort, leaves it
    /// dirty.
    #[test]
    fn a_sorting_order_sorts_the_selection_in_its_run() {
        crate::behavior::tests::with_script_and(0, citizens, |world| {
            let tree = world.spawn(0, 3, 6.5, 6.5, None).unwrap();
            let target = world.spawn(0, 1, 7.5, 7.5, None).unwrap();
            let citizen = world.spawn(1, 2, 4.5, 5.5, None).unwrap();
            let fighter = world.spawn(1, 1, 5.5, 4.5, None).unwrap();
            world.step();
            for id in [fighter, citizen] {
                world.selection_add(1, id);
            }
            assert!(world.moves.selected.dirty[1], "added since the last sort");
            run(world, ATTACK, &[fighter], (target, 0));
            assert!(world.moves.selected.dirty[1], "an attack sorts nothing");
            run(world, GATHER, &[citizen, fighter], (tree, 0));
            assert!(!world.moves.selected.dirty[1], "the gather sorted it");
        });
    }

    /// Repair (004bb27c, `SplitOffOtherUnitsToMoveToTile_005deb70`): the citizens take the
    /// building and draw once, the fighter split off walks to it and draws once.
    #[test]
    fn a_repair_draws_for_its_builders_and_its_split_off_members() {
        crate::behavior::tests::with_script_and(0, citizens, |world| {
            let building = world.spawn(1, 4, 7.5, 7.5, None).unwrap();
            let citizen = world.spawn(1, 2, 4.5, 5.5, None).unwrap();
            let fighter = world.spawn(1, 1, 5.5, 4.5, None).unwrap();
            world.step();
            assert_eq!(run(world, REPAIR, &[citizen, fighter], (building, 0)).0, 2, "both");
            assert_eq!(run(world, REPAIR, &[citizen], (building, 1)).0, 1, "the builders");
            assert_eq!(run(world, REPAIR, &[citizen], (u32::MAX, 0)), (0, 0), "no building");
            let index = world.index_of(building).unwrap();
            world.unit_mut(index).deleted = true;
            assert_eq!(run(world, REPAIR, &[citizen], (building, 0)), (0, 0), "deleted");
        });
    }

    /// With Shift a repair only puts the site at the back of the build queue (004bb38d): the
    /// walk under way goes on untouched. Without, the citizen drops its walk and starts again
    /// with the site first, even a site that needs no work (004bb3a2).
    #[test]
    fn a_shift_repair_leaves_the_order_under_way() {
        crate::behavior::tests::with_script_and(0, citizens, |world| {
            let building = world.spawn(1, 4, 7.5, 7.5, None).unwrap();
            let citizen = world.spawn(1, 2, 4.5, 5.5, None).unwrap();
            world.order_move(1, citizen, (2, 9));
            world.step();
            let before = *world.unit(citizen).unwrap();
            assert!(before.goal.is_some(), "walking");
            run(world, REPAIR, &[citizen], (building, 1));
            let after = *world.unit(citizen).unwrap();
            assert_eq!((after.goal, after.action), (before.goal, before.action), "undisturbed");
            assert_eq!((after.builds[0], after.build_count), (building, 1), "queued");
            run(world, REPAIR, &[citizen], (building, 0));
            assert_ne!(world.unit(citizen).unwrap().goal, before.goal, "the walk is dropped");
        });
    }

    /// A repair's movers never append their walk (004bb27c leaves its fresh group's `+0xb5`
    /// clear, which `SplitOffOtherUnitsToMoveToTile_005deb70` passes on): with Shift, a fighter
    /// walking elsewhere drops that walk for the building, as without, and nothing waits behind.
    #[test]
    fn a_shift_repair_replaces_the_movers_walk() {
        crate::behavior::tests::with_script_and(0, citizens, |world| {
            let building = world.spawn(1, 4, 7.5, 7.5, None).unwrap();
            let citizen = world.spawn(1, 2, 4.5, 5.5, None).unwrap();
            let fighter = world.spawn(1, 1, 5.5, 4.5, None).unwrap();
            world.order_move(1, fighter, (2, 9));
            world.step();
            let before = *world.unit(fighter).unwrap();
            assert!(before.goal.is_some(), "walking");
            assert_eq!(run(world, REPAIR, &[citizen, fighter], (building, 1)).0, 2, "both");
            let after = *world.unit(fighter).unwrap();
            assert_ne!(after.goal, before.goal, "the walk elsewhere is dropped");
            assert!(world.goals_queued(&after).is_empty(), "nothing waits behind");
        });
    }

    /// An attack on a gate's head goes at the part nearest the selection's first unit, and every
    /// member at that one (`EEUGAttackUnit`'s constructor 0060ad45); an attack on any other part
    /// at the part itself.
    #[test]
    fn an_attack_on_a_gate_goes_at_the_part_nearest_the_leader() {
        use crate::behavior::gates::tests::{gate_at, with_gate};
        with_gate(|world| {
            let parts = gate_at(world, 1, (6, 5));
            let left = world.spawn(2, 1, 3.5, 6.5, None).unwrap();
            let right = world.spawn(2, 1, 9.5, 6.5, None).unwrap();
            let at = world.index_of(parts[2]).unwrap();
            let head = world.units()[crate::map::index(at)];
            assert_eq!(world.chain_head(at), at, "the middle leads the chain");
            assert_eq!(world.attacked_part(left, &head), parts[0], "the left post");
            assert_eq!(world.attacked_part(right, &head), parts[4], "the right post");
            let door = *world.unit(parts[1]).unwrap();
            assert_eq!(world.attacked_part(right, &door), parts[1], "the part asked for");
        });
    }

    /// The mixed game 320 at tick 6,242: a priest leads a selection sent at a chain's head, so
    /// the group's goal stays on the head, and so does each member's copy of it (0060b017,
    /// constructed with the leader as its attacker): the soldier beside the near post goes at the
    /// head too. Given the order alone, it goes at the post.
    #[test]
    fn a_priest_at_the_front_keeps_every_member_on_the_head() {
        use crate::behavior::gates::tests::{gate_at, with_gate};
        with_gate(|world| {
            let parts = gate_at(world, 1, (6, 5));
            world.set_war(2, 1, true);
            let soldier = world.spawn(2, 1, 3.5, 6.5, None).unwrap();
            let index = world.index_of(soldier).unwrap();
            let target = |world: &World<'_>| world.unit(soldier).unwrap().goal.target;
            let aimed = |world: &World<'_>, part: u32| {
                let tile = world.attack_tile(world.unit(part).unwrap());
                Target::Unit { id: part, tile }
            };
            let head = aimed(world, parts[2]);
            let goal = crate::behavior::Goal { target: head, player: true, attempts: 0 };
            assert!(world.give_copied_order(index, goal, false));
            assert_eq!(target(world), head, "the copy stays where the leader aimed");
            assert!(world.give_order(index, goal, false));
            assert_eq!(target(world), aimed(world, parts[0]), "its own goal goes at the post");
        });
    }

    /// The mixed game 1020 at tick 11,793: a part that died stays in its chain, so when it is
    /// the nearest the order goes at it, though dead (006311a8 and 005dd463 never ask); a dead
    /// unit of no chain is still no target.
    #[test]
    fn an_attack_on_a_chain_goes_at_its_dead_part_when_nearest() {
        use crate::behavior::gates::tests::{gate_at, with_gate};
        with_gate(|world| {
            let parts = gate_at(world, 1, (6, 5));
            world.set_war(2, 1, true);
            let right = world.spawn(2, 1, 9.5, 6.5, None).unwrap();
            let lone = world.spawn(1, 1, 3.5, 6.5, None).unwrap();
            world.step();
            for id in [parts[4], lone] {
                let index = world.index_of(id).unwrap();
                world.unit_mut(index).hit_points = 0;
                world.kill(index);
            }
            // The fixture's soldiers have no script, so an attack taken is their plain order.
            let order = |world: &World<'_>| world.unit(right).unwrap().order;
            world.order_attack(2, right, lone);
            assert_eq!(order(world), crate::units::Order::Idle, "dead, and of no chain");
            let head = *world.unit(parts[2]).unwrap();
            let part = world.attacked_part(right, &head);
            assert_eq!(part, parts[4], "the dead post is still the nearest");
            world.order_attack(2, right, part);
            assert_eq!(order(world), crate::units::Order::Attack { target: part }, "taken");
        });
    }

    /// A gate's own post at the head of a selection sent at that gate: the part nearest it is
    /// itself, which `PickGateChainPart_006311a8` answers without a look at the attacker.
    #[test]
    fn a_gate_sent_at_itself_goes_at_its_own_part() {
        use crate::behavior::gates::tests::{gate_at, with_gate};
        with_gate(|world| {
            let parts = gate_at(world, 1, (6, 5));
            let head = *world.unit(parts[2]).unwrap();
            assert_eq!(world.attacked_part(parts[0], &head), parts[0], "the post itself");
            assert_eq!(world.attacked_part(parts[4], &head), parts[4], "the other post");
        });
    }

    /// Drop off (004b586f, `SplitOffOtherUnitsToMoveToTile_005deb70`): the fighters split off
    /// walk to the building as one group, taken out of the bigger group they moved in, and draw
    /// once; the citizen takes the order and draws once; nothing without the building.
    #[test]
    fn a_drop_off_sends_its_split_off_members_as_one_group() {
        crate::behavior::tests::with_script_and(0, citizens, |world| {
            let building = world.spawn(1, 4, 7.5, 7.5, None).unwrap();
            let citizen = world.spawn(1, 2, 4.5, 5.5, None).unwrap();
            let fighters = [(5.5, 4.5), (6.5, 4.5), (4.5, 3.5), (5.5, 3.5)]
                .map(|(x, y)| world.spawn(1, 1, x, y, None).unwrap());
            world.step();
            let indexes = fighters.map(|id| world.index_of(id).unwrap());
            let old = world.group_build(1, &indexes).unwrap();
            let sent = [fighters[0], citizen, fighters[1]];
            assert_eq!(run(world, DROP_OFF, &sent, (building, 0)).0, 2, "movers, then citizens");
            let none = crate::active_groups::NO_GROUP;
            let group = |id| world.unit(id).unwrap().group;
            let moved = group(fighters[0]);
            assert!(moved != none && moved != old, "a group of their own");
            assert_eq!(group(fighters[1]), moved, "both in it");
            assert_eq!([group(fighters[2]), group(fighters[3])], [old, old], "the others stay");
            let citizens = group(citizen);
            assert!(citizens != none && citizens != moved, "the drop off's own group");
            for id in [fighters[0], fighters[1]] {
                let goal = world.unit(id).unwrap().goal;
                assert!(matches!(goal.target, Target::Location { .. }), "a walk: {goal:?}");
                assert!(goal.player, "the player's");
            }
            assert_eq!(run(world, DROP_OFF, &[citizen], (u32::MAX, 0)), (0, 0), "no building");
        });
    }

    /// Members split off from a gather leave the bigger group they moved in for one of their
    /// own (`BuildFromSelection_005dd18b`, `EEActiveGroup` in `FUN_005de859`), so their draw
    /// counts them alone.
    #[test]
    fn split_off_members_leave_their_old_group() {
        crate::behavior::tests::with_script_and(0, citizens, |world| {
            let tree = world.spawn(0, 4, 7.5, 7.5, None).unwrap();
            let index = world.index_of(tree).unwrap();
            world.unit_mut(index).amount = 100;
            let fighters = [(5.5, 4.5), (6.5, 4.5), (4.5, 3.5)]
                .map(|(x, y)| world.spawn(1, 1, x, y, None).unwrap());
            world.step();
            let indexes = fighters.map(|id| world.index_of(id).unwrap());
            let old = world.group_build(1, &indexes).unwrap();
            assert_eq!(run(world, GATHER, &fighters[..1], (tree, 0)).0, 1, "one mover");
            let groups = fighters.map(|id| world.unit(id).unwrap().group);
            assert_ne!(groups[0], old, "out of it");
            assert_eq!(groups[1..], [old, old], "the others stay");
        });
    }

    /// A target that boarded before the order ran is off the map, its tile (-10000, -10000):
    /// those that cannot attack it set out for there (005de6ac), as NeoEE's helicopter did for
    /// an airplane inside its airport (fleet game 212, tick 8681), and not for the holder. The
    /// flight is laid as far as the map's edge, along the line to that far point.
    #[test]
    fn an_attack_on_a_unit_aboard_sends_the_unable_off_the_map() {
        let unable = |fixture: &mut Fixture| {
            helicopters(fixture);
            (fixture.classes[2].attack, fixture.classes[2].air_traffic_kind) = (0.0, 1);
        };
        crate::behavior::tests::with_script_and(0, unable, |world| {
            let helicopter = world.spawn(1, 2, 7.5, 6.5, None).unwrap();
            let aboard = world.spawn(1, 1, 5.5, 8.5, None).unwrap();
            world.step();
            let index = world.index_of(aboard).unwrap();
            let target = world.units()[crate::map::index(index)];
            assert_eq!(world.attack_aim(&target), ((5.0, 8.0), (5.0, 8.0)), "on the map");
            world.unit_mut(index).held = true;
            assert_eq!(run(world, ATTACK, &[helicopter], (aboard, 0)).0, 1, "the walk's draw");
            let unit = *world.unit(helicopter).unwrap();
            let Target::Location { x, y, point, facing } = unit.goal.target else {
                panic!("a walk: {:?}", unit.goal)
            };
            assert_eq!(point.at((x, y)), (-10_000.0, -10_000.0), "off the map");
            assert!(facing.required && !facing.engage, "facing it, not to fight on the way");
            world.step();
            assert!(world.unit(helicopter).unwrap().alive, "it flies on");
        });
    }

    /// Soldiers told to attack while aboard their transport (landing game x1, tick 10,906):
    /// `DispatchGoal` asks no member where it is, so each takes the attack's goal and enters
    /// InitialAttackState (2016) aboard, as NeoEE's dump shows; the group draws. Nothing more
    /// comes of it while they are held.
    #[test]
    fn soldiers_aboard_take_an_attacks_goal() {
        use crate::transport::Ferry;
        crate::behavior::tests::with_script_and(
            0,
            |_| {},
            |world| {
                let target = world.spawn(0, 1, 6.5, 6.5, None).unwrap();
                let transport = world.spawn(1, 3, 9.5, 8.5, None).unwrap();
                let riders = [4.5, 5.5].map(|x| world.spawn(1, 1, x, 8.5, None).unwrap());
                world.step();
                for rider in riders {
                    let index = world.index_of(rider).unwrap();
                    let unit = world.unit_mut(index);
                    (unit.held, unit.ferry) = (true, Ferry::Carried { transport });
                }
                // Selected in the same tick's messages, before the upkeep sweeps them out.
                riders.iter().for_each(|rider| world.selection_add(1, *rider));
                assert_eq!(run(world, ATTACK, &riders, (target, 0)).0, 1, "one kind of attackers");
                for rider in riders {
                    let unit = world.unit(rider).unwrap();
                    assert!(
                        unit.held && unit.ferry == Ferry::Carried { transport },
                        "still aboard"
                    );
                    assert_eq!(unit.action, crate::behavior::action::INITIAL_ATTACK_STATE);
                    assert!(matches!(unit.goal.target, Target::Unit { id, .. } if id == target));
                }
                world.step();
                let action = world.unit(riders[0]).unwrap().action;
                assert_eq!(action, crate::behavior::action::INITIAL_ATTACK_STATE, "and wait there");
            },
        );
    }

    /// Explore (004b6202) and heal (004b74e0): one draw per movement kind with members, after
    /// their goals; heal none without its target.
    #[test]
    fn explore_and_heal_draw_once_for_each_kind() {
        crate::behavior::tests::with_script_and(0, helicopters, |world| {
            let fighter = world.spawn(1, 1, 4.5, 5.5, None).unwrap();
            let helicopter = world.spawn(1, 2, 5.5, 4.5, None).unwrap();
            let hurt = world.spawn(1, 1, 6.5, 5.5, None).unwrap();
            world.step();
            assert_eq!(run(world, EXPLORE, &[fighter, helicopter], (0, 0)).0, 2, "two kinds");
            assert_eq!(run(world, HEAL, &[fighter], (hurt, 0)).0, 1, "land");
            assert_eq!(run(world, HEAL, &[fighter, helicopter], (hurt, 0)).0, 2, "two kinds");
            assert_eq!(run(world, HEAL, &[fighter], (u32::MAX, 0)), (0, 0), "no target");
            let index = world.index_of(hurt).unwrap();
            world.unit_mut(index).deleted = true;
            assert_eq!(run(world, HEAL, &[fighter], (hurt, 0)), (0, 0), "deleted");
        });
    }

    /// Attack unit, explore and heal sort each group they build (`BuildFromSelection_005dd18b`
    /// with 1, `FUN_005db33d`): of one class the fewer hit points first, whatever order they
    /// were selected in, and of two classes the slower by its owner's stats, upgrades counted.
    /// So the hurt fighter explores first: the world is the one where the plain orders came in
    /// that order.
    #[test]
    fn explore_gives_its_orders_by_hit_points() {
        let scene = |world: &mut World<'_>| {
            let whole = world.spawn(1, 1, 4.5, 5.5, None).unwrap();
            let hurt = world.spawn(1, 1, 7.5, 5.5, None).unwrap();
            let index = world.index_of(hurt).unwrap();
            world.unit_mut(index).hit_points = 1;
            world.step();
            [whole, hurt]
        };
        let goals = |world: &World<'_>, units: [u32; 2]| {
            units.map(|id| world.unit(id).unwrap().order_goal().target)
        };
        let mut plain = [[Target::None; 2]; 2];
        for (kept, order) in plain.iter_mut().zip([[1usize, 0], [0, 1]]) {
            crate::behavior::tests::with_script_and(
                0,
                |_| {},
                |world| {
                    let units = scene(world);
                    for at in order {
                        let action = Action::Explore { unit: units[at] };
                        world.apply(Command { tick: world.tick(), player: 1, sequence: 0, action });
                    }
                    *kept = goals(world, units);
                },
            );
        }
        assert_ne!(plain[0], plain[1], "the order shows");
        crate::behavior::tests::with_script_and(
            0,
            |_| {},
            |world| {
                let units = scene(world);
                run(world, EXPLORE, &units, (0, 0));
                assert_eq!(goals(world, units), plain[0], "the hurt one first");
            },
        );
        crate::behavior::tests::with_script_and(0, citizens, |world| {
            let units = scene(world);
            let citizen = world.spawn(1, 2, 8.5, 8.5, None).unwrap();
            let [whole, hurt, citizen] =
                [units[0], units[1], citizen].map(|id| world.index_of(id).unwrap());
            let listed = [units[0], units[1], world.units()[citizen as usize].id];
            world.stats_mut(1, 2).maximum_velocity = 9.0;
            let land = (1..=4).find(|kind| world.of_kind(whole, *kind)).unwrap();
            assert_eq!(world.sorted_group(1, &listed, land).members(), [hurt, whole, citizen]);
            world.stats_mut(1, 2).maximum_velocity = 0.01;
            assert_eq!(world.sorted_group(1, &listed, land).members(), [citizen, hurt, whole]);
        });
    }

    /// Smart farmers (004be8b4, `FUN_005de807`): one draw when a citizen is among the members,
    /// none for fighters alone.
    #[test]
    fn smart_farmers_draw_once_for_the_citizens() {
        crate::behavior::tests::with_script_and(0, citizens, |world| {
            let granary = world.spawn(1, 4, 7.5, 7.5, None).unwrap();
            let citizen = world.spawn(1, 2, 4.5, 5.5, None).unwrap();
            let fighter = world.spawn(1, 1, 5.5, 4.5, None).unwrap();
            world.step();
            assert_eq!(run(world, SMART_FARMERS, &[fighter, citizen], (granary, 0)).0, 1);
            assert_eq!(run(world, SMART_FARMERS, &[fighter], (granary, 0)), (0, 0), "none");
        });
    }

    /// Smart farmers with no free farm walk to the granary as one group, which the order finishes
    /// and the tick's end clears (004bec4d, 005dd2aa, 005de3fe): both stand in it as they ask for
    /// their paths, so neither pays to pass the other (0041d083 to 0041d0aa), and in none after.
    /// Mixed games 316 and 317 parted on a citizen going round the granary the other way.
    #[test]
    fn smart_farmers_are_one_group_until_the_ticks_end() {
        crate::behavior::tests::with_script_and(0, citizens, |world| {
            let granary = world.spawn(1, 4, 7.5, 7.5, None).unwrap();
            let citizens = [(4.5, 5.5), (5.5, 4.5)];
            let citizens = citizens.map(|(x, y)| world.spawn(1, 2, x, y, None).unwrap());
            world.step();
            let group = |world: &World<'_>, id: u32| world.unit(id).unwrap().group;
            assert_eq!(run(world, SMART_FARMERS, &citizens, (granary, 0)).0, 1);
            let [first, second] = citizens.map(|id| group(world, id));
            assert_ne!(first, crate::active_groups::NO_GROUP, "in the order's group");
            assert_eq!(first, second, "one company");
            world.finish_groups();
            let after = citizens.map(|id| group(world, id));
            assert_eq!(after, [crate::active_groups::NO_GROUP; 2], "let go at the tick's end");
            assert_eq!(world.moves.groups.live(), 0, "and the group ended");
        });
    }

    /// Add patrol point (004b2f61, `FUN_005dee09`, `FUN_005de44a`): one draw per movement kind
    /// with movers that are not citizens; none for citizens alone.
    #[test]
    fn a_patrol_point_draws_once_for_each_kind_of_patrollers() {
        crate::behavior::tests::with_script_and(0, citizens, |world| {
            let fighter = world.spawn(1, 1, 4.5, 5.5, None).unwrap();
            let citizen = world.spawn(1, 2, 5.5, 4.5, None).unwrap();
            world.step();
            assert_eq!(run(world, ADD_PATROL_POINT, &[citizen], (8, 8)), (0, 0), "citizens");
            assert_eq!(run(world, ADD_PATROL_POINT, &[fighter, citizen], (8, 8)).0, 1, "land");
        });
    }

    /// `EEMAddPatrolPoint::Execute` reads the selection's leader (004b2f8d) before
    /// `BuildFromSelection_005dd18b` sorts it: with the leader walking elsewhere and a unit that
    /// sorts before it patrolling, both start a new patrol, as NeoEE has them do at tick 1306 of
    /// the fleets' game 2; with the patrolling one the leader, its patrol takes the point. The
    /// decoder's sort ahead of the order changes neither.
    #[test]
    fn a_patrol_points_leader_is_the_first_selected() {
        crate::behavior::tests::with_script_and(0, citizens, |world| {
            let first = world.spawn(1, 1, 4.5, 5.5, None).unwrap();
            let second = world.spawn(1, 1, 5.5, 4.5, None).unwrap();
            world.step();
            let patrol = |world: &World<'_>, id| match world.unit(id).unwrap().order_goal().target {
                Target::Patrol { group, .. } => Some(group),
                _ => None,
            };
            world.order_patrol(1, first, (8, 8));
            let old = patrol(world, first).expect("patrolling");
            for (order, moved) in [([first, second], false), ([second, first], true)] {
                world.moves.selected.count[1] = 0;
                order.iter().for_each(|id| world.selection_add(1, *id));
                assert!(world.moves.selected.dirty[1], "to be sorted");
                let sort = Action::SortSelection { order: ADD_PATROL_POINT, target: u32::MAX };
                world.apply(Command { tick: world.tick(), player: 1, sequence: 0, action: sort });
                run(world, ADD_PATROL_POINT, &order, (6, 9));
                assert_eq!(patrol(world, first) != Some(old), moved, "the first unit's patrol");
                assert_eq!(patrol(world, second).is_some(), moved, "the second joins a new one");
            }
        });
    }

    /// Adding a patrol point takes every selected unit out of the group it moves in, the
    /// citizen who will not patrol included (`BuildFromSelection_005dd18b` runs before the
    /// filters): moving with another fighter, both leave it.
    #[test]
    fn a_patrol_point_takes_the_workers_out_of_their_group_too() {
        crate::behavior::tests::with_script_and(0, citizens, |world| {
            let fighter = world.spawn(1, 1, 4.5, 5.5, None).unwrap();
            let citizen = world.spawn(1, 2, 5.5, 4.5, None).unwrap();
            let other = world.spawn(1, 1, 7.5, 4.5, None).unwrap();
            world.step();
            let indexes = [fighter, citizen, other].map(|id| world.index_of(id).unwrap());
            let slot = world.group_build(1, &indexes).unwrap();
            assert_eq!(run(world, ADD_PATROL_POINT, &[fighter, citizen], (8, 8)).0, 1, "land");
            let none = crate::active_groups::NO_GROUP;
            let groups = [fighter, citizen, other].map(|id| world.unit(id).unwrap().group);
            assert!(groups[0] != none && groups[0] != slot, "the patrol's own group");
            assert_eq!(groups[1..], [none, slot], "only the one not selected stays");
        });
    }

    /// Patrol (004ba255) with −1: the leader's town has a patrol group, so its kind's movers
    /// patrol it and draw once; a named point, which the port keeps no unit for, does nothing.
    #[test]
    fn the_patrol_button_draws_once_for_the_town_s_patrollers() {
        let tweak = |fixture: &mut Fixture| {
            let point = usize::from(crate::start::PATH_POINT);
            fixture.classes.resize(point + 1, crate::classes::Class::default());
            fixture.classes[point].present = true;
            fixture.classes[point].hit_points = 1;
            fixture.classes[4].unit_class = 2;
        };
        crate::behavior::tests::with_script_and(0, tweak, |world| {
            world.spawn(1, 4, 5.5, 5.5, None).unwrap();
            world.spawn(1, 4, 8.5, 5.5, None).unwrap();
            world.load_towns();
            let chunk: [u8; 0] = [];
            assert_eq!(world.set_up_players(&chunk), 2, "two points");
            world.start_towns();
            let soldier = world.spawn(1, 1, 8.5, 6.5, None).unwrap();
            world.step();
            assert_eq!(run(world, PATROL, &[soldier], (7, 0)), (0, 0), "no point's id");
            assert_eq!(run(world, PATROL, &[soldier], (u32::MAX, 0)).0, 1, "the town's");
            let goal = world.unit(soldier).unwrap().order_goal().target;
            let Target::Patrol { group: town, .. } = goal else { panic!("patrolling") };
            // A named point (its unit's id): the patrol on that point's group, one draw.
            let point = world.town_points()[1].id;
            assert_eq!(run(world, PATROL, &[soldier], (point, 0)).0, 1, "a named point");
            let goal = world.unit(soldier).unwrap().order_goal().target;
            assert!(matches!(goal, Target::Patrol { group, .. } if group == town), "its group");
        });
    }

    /// Attack ground (004b35b1): one draw a kind for its members that may attack the ground,
    /// made before their goals; a kind with none draws nothing and gets no goal, though its
    /// members leave the group they moved in; nothing before the last member.
    #[test]
    fn an_attack_on_the_ground_draws_before_its_goals() {
        let guns = |fixture: &mut Fixture| {
            helicopters(fixture);
            fixture.classes[1].can_attack_ground = true;
        };
        crate::behavior::tests::with_script_and(0, guns, |world| {
            let gunners = [4.5f32, 5.5].map(|x| world.spawn(1, 1, x, 5.5, None).unwrap());
            let helicopter = world.spawn(1, 2, 5.5, 4.5, None).unwrap();
            world.step();
            let aloft = world.index_of(helicopter).unwrap();
            assert!(world.group_build(1, &[aloft]).is_some(), "it moves in a group");
            let state = world.random_state();
            let action =
                |unit, marks| Action::Member { order: ATTACK_GROUND, unit, a: 7, b: 7, marks };
            let command = |tick, action| Command { tick, player: 1, sequence: 0, action };
            let tick = world.tick();
            world.order_listed_member(command(tick, action(gunners[0], FIRST)));
            assert_eq!(world.random_state(), state, "the order waits for its last member");
            assert!(!world.unit(gunners[0]).unwrap().goal.is_some(), "and gives nothing");
            world.order_listed_member(command(tick, action(helicopter, 0)));
            world.order_listed_member(command(tick, action(gunners[1], LAST)));
            let mut expected = rts_engine::random::Random::with_state(state);
            let _ = expected.integer_stored(0, 1);
            assert_eq!(world.random_state(), expected.state(), "the gunners' one draw");
            for gunner in gunners {
                let goal = world.unit(gunner).unwrap().order_goal().target;
                assert!(matches!(goal, Target::Ground { .. }), "{goal:?}");
            }
            let left = world.unit(helicopter).unwrap();
            assert_eq!(left.group, crate::active_groups::NO_GROUP, "out of its group");
            assert!(!matches!(left.goal.target, Target::Ground { .. }), "and given nothing");
            assert_eq!(run(world, ATTACK_GROUND, &[helicopter], (7, 7)), (0, 0), "nobody may");
        });
    }

    /// Every order run on its list goes to its members' fields and back, the shift flag as
    /// `Action::Queue`, and nothing else is taken.
    #[test]
    fn members_carry_their_plain_orders() {
        let plains = [
            Action::Attack { unit: 4, target: 9 },
            Action::DropOff { unit: 4, building: 9 },
            Action::Queue { unit: 4, order: Queued::Attack { target: 9 } },
            Action::Gather { unit: 4, target: 9 },
            Action::Queue { unit: 4, order: Queued::Gather { target: 9 } },
            Action::Construct { unit: 4, target: 9 },
            Action::Queue { unit: 4, order: Queued::Construct { target: 9 } },
            Action::Patrol { unit: 4, x: 7, y: 8 },
            Action::Explore { unit: 4 },
            Action::SmartFarmers { unit: 4, granary: 9, first: false },
            Action::Heal { unit: 4, target: 9 },
            Action::AttackGround { unit: 4, tile: (7, 8) },
        ];
        for plain in plains {
            let (order, unit, a, b) = fields(plain).expect("an order run on its list");
            assert_eq!(member(order, unit, (a, b)), Some(plain));
            let marked = crate::group_move::member_of(plain, FIRST | LAST);
            assert!(matches!(marked, Some(Action::Member { order: o, .. }) if o == order));
        }
        assert_eq!(fields(Action::Stop { unit: 4 }), None, "not run on a list");
        assert_eq!(member(ATTACK, 4, (9, 2)), None, "a shift flag is 0 or 1");
        assert_eq!(member(EXPLORE, 4, (1, 0)), None, "explore carries nothing");
    }
}
