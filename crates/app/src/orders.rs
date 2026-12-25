//! What a right click asks of the selection, decided from the selection's kind mask
//! (`crate::kinds`) and what is under the cursor, as the original's
//! `EEAMouseClick::IssueRightClickOrder` (00403cf1) decides it (`notes/interface.md` 7.3).
//!
//! The original decides once for the whole selection and sends one message, whose `Execute`
//! splits off the members that cannot carry it out (`game::selection_orders`). The port decides
//! once too ([`decide`]) and sends the order as every selected unit's member ([`on_list`]), so
//! the simulation splits as `Execute` does; a walk is one move on the selection, and a return
//! to base each member's ([`action`]).

use crate::kinds;
use game::world::World;

/// The order a right click gives: the message the original sends, or none.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Order {
    /// Nothing is sent.
    Nothing,
    /// A move to where the click fell (`EEMPathTo`, 0x4d, with the click's point).
    WalkPoint,
    /// A move to where the target stands (0x4d with the target's position).
    WalkUnit,
    /// Gather from the target (`EEMGatherResource`, 0x51).
    Gather,
    /// Build or repair the target, one of the person's own (`EEMRepairUnit`, 0x57).
    Repair,
    /// The selection farms round granary `granary` (`EEMSmartFarmers`, 0x8f).
    SmartFarmers { granary: u32 },
    /// The selection delivers its loads at the target, a drop site (`EEMDropoffResource`, 0x61).
    DropOff,
    /// Heal the target, the selection's panel unit being a healer (`EEMHealUnit`, 0x92).
    Heal,
    /// Attack the target (`EEMAttackUnit`, 0x4c).
    Attack,
    /// The selection boards `transport` (`EEMLoadTransport`, 0x67, the passenger −1).
    Board { transport: u32 },
    /// The target boards the selection's `transport` (0x67 naming the target as its passenger).
    PickUp { transport: u32 },
    /// The selection's planes take the target, an airport or a carrier, as their base
    /// (`EEMReturnToBase`, 0x90).
    ReturnToBase,
    /// `building`'s rally point goes to the click's point (`EEMSetRallyGoal`, 0x66, naming the
    /// target, or −1 over the ground).
    Rally { building: u32 },
}

/// The selection's panel unit (`FUN_006631f5`): its first member, whatever it is. The selection
/// holds only the person's own units in the world, its sweep having dropped the rest.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Panel {
    pub id: u32,
    /// Its object (`class+0x4b8`).
    pub object: u16,
    /// Its class may set a rally point (`class+0x607`).
    pub rallies: bool,
    /// It would heal the target (`class+0x624`, both on the map, the target living,
    /// `CanHealUnit_00630e07`: `World::right_click_heals`).
    pub heals: bool,
}

/// The selection's transport of the kind its mask names first (`FUN_00403ade` with
/// `EEGroup::FindMemberOfUnitClass_005f658e`): its first member of unit class 17, 16, 18 or 29
/// for the mask bits 0x80, 0x100, 0x200 and 0x4000, tried in that order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Carrier {
    pub id: u32,
    pub object: u16,
    /// Its construction is finished (`+0x340` on its complex part).
    pub finished: bool,
}

/// What the decision needs to know of the selection.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Party {
    /// How many are selected (`EEGroup` slot 6).
    pub count: u32,
    /// The selection's kind mask (`+0x38`).
    pub mask: u32,
    /// Every member is of unit class 2 (`CountMembersOfUnitClass_005f65eb(2)` the count).
    pub buildings: bool,
    pub panel: Option<Panel>,
    /// `None` when the mask names no transport, or the selection holds none of its class.
    pub carrier: Option<Carrier>,
}

/// What the decision needs to know of the unit under the cursor.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Target {
    pub id: u32,
    /// The person's own (`+0x18` the person).
    pub ours: bool,
    /// The person is at war with its owner (`player+0x9e4 + slot·4`); never for its own.
    pub war: bool,
    /// Owned by the world (slot 0, `+0x18`'s `+0x45c`).
    pub world: bool,
    pub object: u16,
    pub unit_class: i32,
    /// Its class is a building (class slot 21).
    pub building: bool,
    /// Below its class's hit points (`+0x3c` under `stats+0x144`).
    pub damaged: bool,
    /// On the map (`+8`, the port's not held).
    pub placed: bool,
    /// Finished (`+0x340`, the port's not a foundation).
    pub finished: bool,
    /// A scenario holds it (`+0x33b`).
    pub frozen: bool,
    /// `IsTargetableClass_00631a09`.
    pub targetable: bool,
    /// Hit points above 0.
    pub living: bool,
    /// A resource with stock: a type (`+0x38`) and at least one left (`+0x40`).
    pub stock: bool,
    /// A `dbanimals` record names its object (`class+0x5d0` other than 1000).
    pub animal: bool,
    /// Its family (`class+0x4c4`).
    pub family: i32,
    /// A drop site (`FUN_00404aee`, objects 0x24 and 0x41 with it).
    pub drop_site: bool,
    /// One of the selection's own.
    pub selected: bool,
    /// The selection's first citizen may gather it (`CanGatherTarget_00616255`), or its first
    /// fishing boat may.
    pub gathered: bool,
    /// The one granary beside it when it is a Farm with exactly one and more than one unit is
    /// selected (`FindAdjacentGranaries_0062fb49`).
    pub granary: Option<u32>,
}

/// The airport and the two carriers (objects 0x42, 0x7e, 0x7f).
const PLANE_BASES: [u16; 3] = [0x42, 0x7e, 0x7f];
/// The path point (object 223).
const PATH_POINT: u16 = 0xdf;
/// The Farm (object 42) and the granaries (objects 0x34 and 0x2ba).
const FARM: u16 = 0x2a;
const GRANARIES: [u16; 2] = [0x34, 0x2ba];
/// The transports' bits, tried in this order, and the unit class each looks for.
const CARRIERS: [(u32, i32); 4] = [
    (kinds::HELICOPTER_TRANSPORT, 17),
    (kinds::LAND_TRANSPORT, 16),
    (kinds::NAVAL_TRANSPORT, 18),
    (kinds::FORTRESS, 29),
];

/// The order a right click on `target` (none over the ground, or over a unit out of the
/// person's sight) gives a selection like `party` (00403cf1, its branch for a click; the
/// original's other caller, with the formation byte at `+0x1f`, is `crate::minimap_mouse`'s).
pub fn decide(party: Party, target: Option<Target>) -> Order {
    if party.count == 0 {
        return Order::Nothing;
    }
    // A selection of buildings alone sets the panel unit's rally point at the click.
    if party.buildings && party.mask == kinds::BUILDING {
        return match party.panel {
            Some(panel) if panel.rallies => Order::Rally { building: panel.id },
            _ => Order::Nothing,
        };
    }
    let Some(t) = target else { return Order::WalkPoint };
    if t.placed && t.frozen {
        return Order::WalkPoint;
    }
    if !t.targetable {
        return Order::Nothing;
    }
    let citizens = party.mask & kinds::CITIZEN != 0;
    let order = if t.gathered {
        gathered(citizens, party, t)
    } else if t.ours || !t.war {
        friendly(citizens, party, t)
    } else {
        hostile(citizens, party, t)
    };
    assert!(order != Order::Attack || t.war, "only an enemy is attacked");
    assert!(order != Order::Repair || t.ours, "only the person's own is repaired");
    assert!(order != Order::DropOff || t.ours, "only at one's own drop site");
    order
}

/// A target the selection's first citizen or fisher may gather: one's own building is repaired
/// when damaged with citizens selected, a Farm with one granary beside it is smart-farmed by a
/// group, any other building of one's own is gathered from; one's own anything else gets no
/// order; another's is gathered.
fn gathered(citizens: bool, party: Party, t: Target) -> Order {
    let order = if !t.ours {
        Order::Gather
    } else if citizens && t.building && t.damaged {
        Order::Repair
    } else if !t.building {
        Order::Nothing
    } else if let Some(granary) = t.granary.filter(|_| party.count > 1 && t.object == FARM) {
        Order::SmartFarmers { granary }
    } else {
        Order::Gather
    };
    assert!(t.gathered, "only what may be gathered");
    assert!(order != Order::Repair || citizens, "citizens repair");
    order
}

/// One's own or a player at peace: healed by a healing panel unit; another's walked to; one's
/// own repaired, delivered to, boarded by kind, used as a base, or walked to.
fn friendly(citizens: bool, party: Party, t: Target) -> Order {
    if party.panel.is_some_and(|p| p.heals) {
        return Order::Heal;
    }
    if !t.ours {
        return Order::WalkUnit;
    }
    if citizens && t.building && t.damaged {
        return Order::Repair;
    }
    if t.drop_site {
        return if GRANARIES.contains(&t.object) {
            Order::SmartFarmers { granary: t.id }
        } else {
            Order::DropOff
        };
    }
    if let Some((bit, _)) = CARRIERS.iter().find(|(bit, _)| party.mask & bit != 0) {
        assert!(party.mask & bit != 0, "the mask names it");
        return carried(party, t);
    }
    let order = if [16, 17, 18, 29].contains(&t.unit_class) && t.placed && t.finished {
        Order::Board { transport: t.id }
    } else if t.object == PATH_POINT {
        Order::WalkPoint
    } else if PLANE_BASES.contains(&t.object) {
        Order::ReturnToBase
    } else if t.selected {
        Order::WalkPoint
    } else {
        Order::WalkUnit
    };
    assert!(t.ours, "one's own");
    order
}

/// A selection holding a transport, on one of the person's own units (`FUN_00403ade`): on the
/// transport itself, finished, the rest of the selection boards it; on another of the same
/// object, on the map and finished, the selection boards that one; otherwise a finished
/// transport picks the target up.
fn carried(party: Party, t: Target) -> Order {
    let Some(carrier) = party.carrier else { return Order::Nothing };
    if carrier.id == t.id && carrier.finished {
        return if party.count < 2 { Order::Nothing } else { Order::Board { transport: t.id } };
    }
    let order = if t.object == carrier.object && party.count >= 2 && t.placed && t.finished {
        Order::Board { transport: t.id }
    } else if carrier.finished {
        Order::PickUp { transport: carrier.id }
    } else {
        Order::Nothing
    };
    assert!(order == Order::Nothing || carrier.finished || t.finished, "a finished transport");
    order
}

/// A player at war: one without stock is attacked while it lives and walked past when dead; the
/// world's stock is gathered, but a selection without citizens on a non-animal sets an airport's
/// or carrier's rally on it (a carrier not for family 0x12) or walks there.
fn hostile(citizens: bool, party: Party, t: Target) -> Order {
    if !(t.world && t.stock) {
        return if t.living { Order::Attack } else { Order::WalkPoint };
    }
    if citizens || t.animal {
        return Order::Gather;
    }
    let Some(panel) = party.panel else { return Order::Nothing };
    let carrier = matches!(panel.object, 0x7e | 0x7f);
    let order = if panel.object == 0x42 || (carrier && t.family != 0x12) {
        Order::Rally { building: panel.id }
    } else {
        Order::WalkPoint
    };
    assert!(t.war && t.world, "the world's stock");
    order
}

/// The [`Party`] of `selected` (the panel unit first), whose kind mask is `mask`
/// ([`kinds::of_selection`], computed once for the click), for the person in slot `player`,
/// against unit `target` when there is one.
pub fn party(
    world: &World<'_>,
    (player, mask): (u8, u32),
    selected: &[u32],
    target: Option<u32>,
) -> Party {
    let alive: Vec<&game::units::Unit> =
        selected.iter().filter_map(|id| world.unit(*id)).filter(|u| u.alive).collect();
    let unit_class = |u: &game::units::Unit| world.kind(u.owner, u.class).unit_class;
    let panel = selected.first().and_then(|id| world.unit(*id)).map(|u| Panel {
        id: u.id,
        object: u.class,
        rallies: world.class(u.class).is_some_and(|c| c.can_set_rally_point),
        heals: target.is_some_and(|t| world.right_click_heals(u.id, t)),
    });
    let carrier = CARRIERS.iter().find(|(bit, _)| mask & bit != 0).and_then(|(_, class)| {
        let found = alive.iter().find(|u| unit_class(u) == *class)?;
        Some(Carrier { id: found.id, object: found.class, finished: !found.foundation })
    });
    let party = Party {
        count: u32::try_from(selected.len()).expect("a bounded selection"),
        mask,
        buildings: !selected.is_empty() && alive.len() == selected.len() && {
            alive.iter().all(|u| unit_class(u) == 2)
        },
        panel,
        carrier,
    };
    assert!(selected.len() <= crate::select::SELECTED_MAX, "a bounded selection");
    assert!(usize::from(player) < game::world::PLAYER_COUNT_MAX, "a slot");
    assert!(party.carrier.is_none_or(|c| selected.contains(&c.id)), "one of the selection");
    party
}

/// The [`Target`] unit `id` is to the person in slot `player` with `selected` selected; `None`
/// when it does not exist.
pub fn target(
    world: &World<'_>,
    (player, mask): (u8, u32),
    selected: &[u32],
    id: u32,
) -> Option<Target> {
    let unit = world.unit(id)?;
    let class = world.class(unit.class)?;
    let kind = world.kind(unit.owner, unit.class);
    let ours = unit.owner == player;
    let first =
        |bits: u32| selected.iter().copied().find(|s| kinds::of_unit(world, *s) & bits != 0);
    let gathered = [kinds::CITIZEN, kinds::FISHER]
        .into_iter()
        .any(|bits| mask & bits != 0 && first(bits).is_some_and(|g| world.may_gather(g, id)));
    let building = game::units::is_building(class);
    let object = unit.class;
    // `IsDropSiteClass_00404aee`, and the Dock and the Navy Yard (objects 0x24, 0x41) besides.
    let drop_site = world.drop_site_class(unit) || object == 0x24 || object == 0x41;
    let seen = Target {
        id,
        ours,
        war: !ours && world.at_war(player, unit.owner),
        world: unit.owner == 0,
        object,
        unit_class: class.unit_class,
        building,
        damaged: unit.hit_points < kind.hit_points,
        placed: !unit.held,
        finished: !unit.foundation,
        frozen: unit.frozen,
        targetable: kinds::targetable(class, object),
        living: unit.hit_points > 0,
        stock: class.resource_type != 0 && unit.amount >= 1,
        animal: class.animal,
        family: class.family,
        drop_site,
        selected: selected.contains(&id),
        gathered,
        granary: if selected.len() > 1 { world.lone_granary_beside(id) } else { None },
    };
    assert_eq!(seen.ours, unit.owner == player, "ours by owner");
    assert!(!seen.war || !seen.ours, "never at war with oneself");
    Some(seen)
}

/// The first of `candidates` (a unit's id, its tile and whether its class is a tree, class
/// `+0x619`) standing on `tile`: what `IssueRightClickOrder` (00403cf1) takes for the target of
/// a right click on the ground by a selection of citizens, when the picker found no unit. It
/// walks the tile's list (`FUN_0066322b`'s second half, the tile record's units at `+8`) for the
/// first with the tree flag. The port's list is in unit order **[likely]**.
pub fn tree_listed_on(candidates: &[(u32, (u32, u32), bool)], tile: (u32, u32)) -> Option<u32> {
    let found = candidates.iter().find(|(_, at, tree)| *tree && *at == tile).map(|c| c.0);
    assert!(found.is_none_or(|id| candidates.iter().any(|c| c.0 == id && c.2)), "a tree");
    assert!(found.is_none_or(|id| candidates.iter().any(|c| c.0 == id && c.1 == tile)), "on it");
    found
}

/// The tree a citizen's right click on the ground at `tile` takes as its target
/// (`IssueRightClickOrder` 00403cf1, the branch after the picker found nothing: only when the
/// person has explored the tile, `FUN_00404a8a`, and sees the tree, as the picker's own
/// candidates are seen): the first standing tree class (resource type 3) unit on the tile.
pub fn tree_under_ground_click(
    world: &World<'_>,
    player: u8,
    tile: (u32, u32),
    in_sight: impl Fn(&game::units::Unit) -> bool,
) -> Option<u32> {
    assert!(usize::from(player) < game::world::PLAYER_COUNT_MAX, "a slot");
    if tile.0 >= world.map().side() || tile.1 >= world.map().side() || !world.explored(player, tile)
    {
        return None;
    }
    let listed: Vec<(u32, (u32, u32), bool)> = world
        .units()
        .iter()
        .filter(|u| crate::picker::stands(world, u) && u.x >= 0.0 && u.y >= 0.0 && in_sight(u))
        .map(|u| (u.id, u.tile(), world.class(u.class).is_some_and(|c| c.resource_type == 3)))
        .collect();
    tree_listed_on(&listed, tile)
}

/// Whether a right click's tree target is dropped as unreachable by this selection
/// (`IssueRightClickOrder` 00403cf1 at 00404155, `FUN_005f6454`): when the picked unit is a tree
/// (class `+0x619`) and the selection holds no citizen (its kind mask's bit 0), the group's
/// tile allowance tables (class slot 10, `BuildTileAllowanceTable` 0061e60c, 17 flags each) are
/// ANDed from all-true (`FUN_0044e4ba`), and the tree is dropped, so the click counts as the
/// ground, when the result's entry 4 (the forest path kind) is set: every member may walk
/// through forest. An empty group leaves the table all-true.
pub fn tree_dropped(
    target_is_tree: bool,
    has_citizen: bool,
    forest_allowed: impl IntoIterator<Item = bool>,
) -> bool {
    let dropped = target_is_tree && !has_citizen && forest_allowed.into_iter().all(|ok| ok);
    assert!(!dropped || !has_citizen, "a citizen selection keeps its tree");
    assert!(!dropped || target_is_tree, "only a tree is dropped");
    dropped
}

/// The action `order` gives unit `id` against unit `target`, when the unit can carry it out;
/// `None` when it cannot, and should walk instead. Rallies, walks and nothing are the caller's.
pub fn action(
    world: &World<'_>,
    order: Order,
    id: u32,
    target: u32,
) -> Option<game::command::Action> {
    use game::command::Action;
    let unit = world.unit(id)?;
    let kind = world.kind(unit.owner, unit.class);
    let gathers = kind.gather_milliseconds.iter().any(|m| *m > 0);
    let action = match order {
        Order::Gather if gathers => Action::Gather { unit: id, target },
        Order::Repair if kind.work_rate > 0.0 => Action::Construct { unit: id, target },
        Order::SmartFarmers { granary } => Action::SmartFarmers { unit: id, granary, first: false },
        Order::DropOff => Action::DropOff { unit: id, building: target },
        Order::Board { transport } if id != transport && kind.maximum_velocity > 0.0 => {
            Action::Load { unit: id, transport }
        }
        // A priest's attack is its conversion (`notes/combat.md` 4.2), so the attack message the
        // right click sends an enemy reaches it too, and Shift queues it like any attack.
        Order::Attack if kind.attack > 0.0 || world.may_convert(id, target) => {
            Action::Attack { unit: id, target }
        }
        Order::Heal if world.right_click_heals(id, target) => Action::Heal { unit: id, target },
        Order::ReturnToBase => Action::ReturnToBase { unit: id, airport: target },
        _ => return None,
    };
    assert!(action.ordered_unit().is_none_or(|u| u == id), "the action is the unit's own");
    assert!(!matches!(order, Order::WalkPoint | Order::WalkUnit), "walking is the caller's");
    Some(action)
}

/// The actions a right click's order sends when the original's message runs on the selection's
/// whole list (`game::selection_orders`, `game::group_load`): attack (0x4c), gather (0x51),
/// repair (0x57), drop off (0x61), smart farmers (0x8f), heal (0x92) and the selection's load
/// (0x67); and the return to base (0x90), one message whose `Execute` walks the selection
/// (`game::group_move::RETURN_TO_BASE`). The original sends one message for the selection (00403cf1), and its `Execute`
/// splits off the members that cannot carry it out (`notes/network_messages.md` 8.2), so every
/// selected unit goes as a member, in `selected`'s order, the first and last marked, each
/// queued with Shift as its message's flag says ([`shifted`]); the last member's run sorts the
/// selection first where its `Execute` does (`game::selection_orders`). `None` for the other
/// orders.
pub fn on_list(
    order: Order,
    target: u32,
    selected: &[u32],
    shift: bool,
) -> Option<Vec<game::command::Action>> {
    use game::command::Action;
    use game::group_move::{FIRST, LAST};
    if !matches!(
        order,
        Order::Attack
            | Order::Gather
            | Order::Repair
            | Order::DropOff
            | Order::SmartFarmers { .. }
            | Order::Heal
            | Order::Board { .. }
            | Order::ReturnToBase
    ) {
        return None;
    }
    let plain = |unit| match order {
        Order::Attack => Action::Attack { unit, target },
        Order::Gather => Action::Gather { unit, target },
        Order::Repair => Action::Construct { unit, target },
        Order::DropOff => Action::DropOff { unit, building: target },
        Order::SmartFarmers { granary } => Action::SmartFarmers { unit, granary, first: false },
        Order::Heal => Action::Heal { unit, target },
        Order::Board { transport } => Action::Load { unit, transport },
        Order::ReturnToBase => Action::ReturnToBase { unit, airport: target },
        _ => unreachable!("only the orders run on the list"),
    };
    let mut actions = Vec::with_capacity(selected.len() + 1);
    let last = selected.len().saturating_sub(1);
    for (at, &unit) in selected.iter().enumerate() {
        let mut marks = 0;
        if at == 0 {
            marks |= FIRST;
        }
        if at == last {
            marks |= LAST;
        }
        let action = if shift { shifted(plain(unit)) } else { plain(unit) };
        let mut member = game::group_move::member_of(action, marks)
            .or_else(|| game::group_load::load_member(action, marks))
            .expect("an order run on its list");
        // Smart farmers' message carries Shift's byte too, though nothing reads it (00403cf1
        // copies the key state's bit 0 into `+0x14`).
        if let Action::Member { order: 0x8f, b, .. } = &mut member {
            *b = u32::from(shift);
        }
        actions.push(member);
    }
    assert_eq!(actions.len(), selected.len(), "a member each");
    assert!(selected.is_empty() || matches!(actions.last(), Some(Action::Member { .. })));
    Some(actions)
}

/// The unit `player`'s rally of `building` names for a click on `target`: `target` itself, or
/// none, which leaves the clicked point alone, where naming it closes NeoEE on every machine a
/// little later (`notes/original_bugs.md` 8). An Airport's or an airplane's rally on one's own
/// whole building with garrison room becomes a garrison goal that the next airplane launched
/// copies, and the original's flight planner (005fb8e7) reads such a goal through null. A
/// damaged building is repaired, and a Farm built, which an airplane takes as a place: those
/// are named as before, as is everything for any other building's rally **[port]**.
pub fn rally_on(world: &World<'_>, player: u8, building: u32, target: u32) -> u32 {
    const AIRPORT: u16 = 0x42;
    const AIRPLANE: i32 = 3;
    assert!(player > 0, "a person's rally");
    let flies = world
        .unit(building)
        .is_some_and(|u| u.class == AIRPORT || world.kind(u.owner, u.class).unit_class == AIRPLANE);
    let garrisons = world.unit(target).is_some_and(|on| {
        let kind = world.kind(on.owner, on.class);
        on.owner == player && kind.garrison_capacity > 0 && on.hit_points >= kind.hit_points
    });
    let named = if flies && garrisons { game::command::NO_TARGET } else { target };
    assert!(named == target || garrisons, "only one's own building goes unnamed");
    named
}

/// A right-click order given with Shift held: the order appended behind the unit's goal
/// (`Action::Queue`) for a walk, an attack, a gather, a repair and a return to base, the
/// orders whose messages the original's right click flags with Shift
/// (`EEAMouseClick::IssueRightClickOrder` 00403cf1 copies the key bit into `EEMPathTo`,
/// `EEMAttackUnit`, `EEMGatherResource`, `EEMRepairUnit` and `EEMReturnToBase`), and a rally
/// with its append byte (a priest's conversion is its attack, and queues as one); any other
/// order unchanged: boarding, healing (`EEMHealUnit` 0x92, 20 bytes, has no byte for it, and
/// heal mode `HealModeMouse_00659391` ends on its click) and the drop-off carry no flag, and
/// smart farmers' is never read. A walk in a group's pace queues as a plain move **[port: the
/// queued goal keeps no pace]**.
pub fn shifted(action: game::command::Action) -> game::command::Action {
    use game::command::{Action, Queued};
    let (unit, order) = match action {
        Action::Move { unit, goal } | Action::MoveAt { unit, goal, .. } => {
            (unit, Queued::Move { goal })
        }
        Action::Attack { unit, target } => (unit, Queued::Attack { target }),
        Action::Gather { unit, target } => (unit, Queued::Gather { target }),
        Action::Construct { unit, target } => (unit, Queued::Construct { target }),
        Action::ReturnToBase { unit, airport } => (unit, Queued::ReturnToBase { airport }),
        Action::SetRally { building, tile, target } => (building, Queued::Rally { tile, target }),
        _ => return action,
    };
    let queued = Action::Queue { unit, order };
    assert_eq!(order.plain(unit), queued.queued().unwrap().0, "the same order");
    assert!(!matches!(action, Action::Queue { .. }), "queued once");
    queued
}

#[cfg(test)]
mod tests {
    use super::{Carrier, Order, Panel, Party, Target, decide};
    use crate::kinds;

    /// A right click on a tile takes the first tree standing on it (the tile's list order),
    /// and nothing when the tile holds none or only other units.
    #[test]
    fn a_ground_click_takes_the_first_tree_on_its_tile() {
        use super::tree_listed_on;
        let listed = [(1, (4, 4), false), (2, (5, 4), true), (3, (4, 4), true), (4, (4, 4), true)];
        assert_eq!(tree_listed_on(&listed, (4, 4)), Some(3));
        assert_eq!(tree_listed_on(&listed, (5, 4)), Some(2));
        assert_eq!(tree_listed_on(&listed, (6, 4)), None);
        assert_eq!(tree_listed_on(&[], (4, 4)), None);
    }

    /// An order the original runs on the selection's list goes as every selected unit's member,
    /// first and last marked, with Shift's queue as its message's flag says; a selection's load
    /// is the load's member, a return to base its own with Shift's flag; a walk is none.
    #[test]
    fn listed_orders_go_to_every_member() {
        use super::on_list;
        use game::command::{Action, Queued};
        use game::group_move::{FIRST, LAST};
        let selected = [7, 8, 9];
        let gather = on_list(Order::Gather, 42, &selected, false).unwrap();
        let marks: Vec<u8> = gather
            .iter()
            .map(|a| match a {
                Action::Member { order: 0x51, a: 42, b: 0, marks, .. } => *marks,
                other => panic!("{other:?}"),
            })
            .collect();
        assert_eq!(marks, [FIRST, 0, LAST], "every member, the first and last marked");
        let queued = on_list(Order::Attack, 5, &selected[..1], true).unwrap();
        let back = game::group_move::member(0x4c, 7, (5, 1));
        assert_eq!(back, Some(Action::Queue { unit: 7, order: Queued::Attack { target: 5 } }));
        assert!(
            matches!(queued[..], [Action::Member { order: 0x4c, unit: 7, a: 5, b: 1, marks }]
                if marks == FIRST | LAST),
            "an attack carries Shift: {queued:?}"
        );
        let board = on_list(Order::Board { transport: 9 }, 9, &selected, false).unwrap();
        assert!(board.iter().all(|a| matches!(a, Action::Member { order: 0x67, a: 9, .. })));
        assert_eq!(board.len(), 3, "the transport too: the load's list leaves it out");
        let farmers = on_list(Order::SmartFarmers { granary: 3 }, 11, &selected, true).unwrap();
        assert!(
            farmers.iter().all(|a| matches!(a, Action::Member { order: 0x8f, a: 3, b: 1, .. }))
        );
        assert!(on_list(Order::WalkUnit, 5, &selected, false).is_none(), "a walk is the caller's");
        let back = on_list(Order::ReturnToBase, 5, &selected, true).unwrap();
        assert!(back.iter().all(|a| matches!(a, Action::Member { order: 0x90, a: 5, b: 1, .. })));
    }

    /// A tree picked by a selection with no citizen is dropped when every member may pass
    /// forest (`FUN_005f6454`'s intersection, entry 4), and kept when one cannot.
    #[test]
    fn a_tree_is_dropped_when_all_non_citizens_pass_forest() {
        assert!(super::tree_dropped(true, false, [true, true]));
        assert!(!super::tree_dropped(true, false, [true, false]), "one blocked member keeps it");
        assert!(super::tree_dropped(true, false, []), "an empty table is all set");
        assert!(!super::tree_dropped(true, true, [true]), "citizens gather it");
        assert!(!super::tree_dropped(false, false, [true]), "not a tree");
    }

    /// Shift turns a walk (in a group's pace or alone), an attack, a gather, a repair, a return
    /// to base and a rally into the same order queued; boarding, garrisoning, a drop-off and an
    /// attack on the ground stay as they are.
    #[test]
    fn shift_queues_the_flagged_right_click_orders() {
        use game::command::{Action, Queued};
        let queue = |order| Action::Queue { unit: 7, order };
        let at = Action::MoveAt { unit: 7, goal: (3, 4), pace: 9 };
        assert_eq!(super::shifted(at), queue(Queued::Move { goal: (3, 4) }), "a walk queues");
        let walk = Action::Move { unit: 7, goal: (3, 4) };
        assert_eq!(super::shifted(walk), queue(Queued::Move { goal: (3, 4) }));
        let attack = Action::Attack { unit: 7, target: 9 };
        assert_eq!(super::shifted(attack), queue(Queued::Attack { target: 9 }));
        let gather = Action::Gather { unit: 7, target: 9 };
        assert_eq!(super::shifted(gather), queue(Queued::Gather { target: 9 }));
        let repair = Action::Construct { unit: 7, target: 9 };
        assert_eq!(super::shifted(repair), queue(Queued::Construct { target: 9 }));
        let home = Action::ReturnToBase { unit: 7, airport: 9 };
        assert_eq!(super::shifted(home), queue(Queued::ReturnToBase { airport: 9 }));
        let rally = Action::SetRally { building: 7, tile: (3, 4), target: 9 };
        assert_eq!(super::shifted(rally), queue(Queued::Rally { tile: (3, 4), target: 9 }));
        for plain in [
            Action::Load { unit: 7, transport: 9 },
            Action::Garrison { unit: 7, container: 9 },
            Action::DropOff { unit: 7, building: 9 },
            Action::AttackGround { unit: 7, tile: (3, 4) },
        ] {
            assert_eq!(super::shifted(plain), plain, "no flag: {plain:?}");
        }
    }

    const CITIZENS: Party =
        Party { count: 3, mask: kinds::CITIZEN, buildings: false, panel: None, carrier: None };
    const SOLDIERS: Party = Party { mask: kinds::SOLDIER, ..CITIZENS };
    /// A target that may be targeted, on the map, finished and alive, of nobody in particular.
    const UNIT: Target = Target {
        id: 50,
        ours: false,
        war: false,
        world: false,
        object: 9,
        unit_class: 5,
        building: false,
        damaged: false,
        placed: true,
        finished: true,
        frozen: false,
        targetable: true,
        living: true,
        stock: false,
        animal: false,
        family: 0,
        drop_site: false,
        selected: false,
        gathered: false,
        granary: None,
    };

    /// 00403cf1's gather branch: what the first citizen may gather is gathered when another's;
    /// one's own damaged building is repaired, a Farm with one granary beside it smart-farmed by
    /// a group, one's own non-building given nothing.
    #[test]
    fn gatherers_gather_repair_and_smart_farm() {
        let tree = Target { world: true, war: true, stock: true, gathered: true, ..UNIT };
        assert_eq!(decide(CITIZENS, Some(tree)), Order::Gather);
        let farm = Target { ours: true, building: true, object: 0x2a, granary: Some(7), ..tree };
        let farm = Target { world: false, war: false, ..farm };
        assert_eq!(decide(CITIZENS, Some(farm)), Order::SmartFarmers { granary: 7 });
        let alone = Party { count: 1, ..CITIZENS };
        assert_eq!(decide(alone, Some(farm)), Order::Gather, "one citizen gathers");
        let hurt = Target { damaged: true, ..farm };
        assert_eq!(decide(CITIZENS, Some(hurt)), Order::Repair, "a damaged farm is repaired");
        let sheep = Target { building: false, ..farm };
        assert_eq!(decide(CITIZENS, Some(sheep)), Order::Nothing, "one's own animal");
    }

    /// The friendly branch: a healing panel unit heals first; an ally is walked to; one's own:
    /// repair, drop-off (smart farmers at a granary), boarding a transport, the airport as a
    /// base, the path point and the selection's own at the click, the rest at the unit.
    #[test]
    fn one_s_own_units_by_kind() {
        let healer = Panel { id: 1, object: 0x10, rallies: false, heals: true };
        let ally = UNIT;
        let healing = Party { panel: Some(healer), ..SOLDIERS };
        assert_eq!(decide(healing, Some(ally)), Order::Heal);
        assert_eq!(decide(SOLDIERS, Some(ally)), Order::WalkUnit, "an ally is walked to");
        let own = Target { ours: true, ..UNIT };
        let center = Target { building: true, drop_site: true, object: 0x23, ..own };
        assert_eq!(decide(CITIZENS, Some(center)), Order::DropOff);
        assert_eq!(decide(SOLDIERS, Some(center)), Order::DropOff, "whoever is selected");
        let hurt = Target { damaged: true, ..center };
        assert_eq!(decide(CITIZENS, Some(hurt)), Order::Repair, "repair before the drop-off");
        let granary = Target { object: 0x34, ..center };
        assert_eq!(decide(CITIZENS, Some(granary)), Order::SmartFarmers { granary: 50 });
        let boat = Target { unit_class: 18, ..own };
        assert_eq!(decide(SOLDIERS, Some(boat)), Order::Board { transport: 50 });
        let site = Target { finished: false, ..boat };
        assert_eq!(decide(SOLDIERS, Some(site)), Order::WalkUnit, "an unfinished one");
        let airport = Target { object: 0x42, unit_class: 2, building: true, ..own };
        assert_eq!(decide(SOLDIERS, Some(airport)), Order::ReturnToBase);
        let point = Target { object: 0xdf, ..own };
        assert_eq!(decide(SOLDIERS, Some(point)), Order::WalkPoint);
        assert_eq!(decide(SOLDIERS, Some(Target { selected: true, ..own })), Order::WalkPoint);
        assert_eq!(decide(SOLDIERS, Some(own)), Order::WalkUnit);
    }

    /// `FUN_00403ade`: a selection with a naval transport, on the transport itself, boards it
    /// (two or more selected); on another of its object, boards that one; on anything else of
    /// one's own the transport picks it up, when finished.
    #[test]
    fn transports_board_or_pick_up_by_kind() {
        let carrier = Carrier { id: 60, object: 0x30, finished: true };
        let party = Party {
            count: 2,
            mask: kinds::NAVAL_TRANSPORT | kinds::SOLDIER,
            carrier: Some(carrier),
            ..SOLDIERS
        };
        let own = Target { ours: true, ..UNIT };
        let itself = Target { id: 60, object: 0x30, unit_class: 18, ..own };
        assert_eq!(decide(party, Some(itself)), Order::Board { transport: 60 });
        let alone = Party { count: 1, ..party };
        assert_eq!(decide(alone, Some(itself)), Order::Nothing, "nobody else to board");
        let other = Target { id: 61, ..itself };
        assert_eq!(decide(party, Some(other)), Order::Board { transport: 61 });
        assert_eq!(decide(party, Some(own)), Order::PickUp { transport: 60 });
        let unfinished = Party { carrier: Some(Carrier { finished: false, ..carrier }), ..party };
        assert_eq!(decide(unfinished, Some(own)), Order::Nothing);
    }

    /// The hostile branch and the edges: an enemy living is attacked, dead walked past; the
    /// world's animal gathered; a non-animal's stock rallies an airport's planes; a selection of
    /// buildings rallies at the click; the ground walks; a held or untargetable unit.
    #[test]
    fn enemies_the_world_and_buildings() {
        let enemy = Target { war: true, ..UNIT };
        assert_eq!(decide(SOLDIERS, Some(enemy)), Order::Attack);
        let dead = Target { living: false, ..enemy };
        assert_eq!(decide(SOLDIERS, Some(dead)), Order::WalkPoint);
        let deer = Target { world: true, stock: true, animal: true, ..enemy };
        assert_eq!(decide(SOLDIERS, Some(deer)), Order::Gather, "the hunt");
        let gold = Target { animal: false, ..deer };
        let airport = Panel { id: 3, object: 0x42, rallies: true, heals: false };
        let planes = Party { panel: Some(airport), ..SOLDIERS };
        assert_eq!(decide(planes, Some(gold)), Order::Rally { building: 3 });
        assert_eq!(decide(SOLDIERS, Some(gold)), Order::Nothing, "no panel unit");
        let hall = Panel { id: 4, object: 0x23, rallies: true, heals: false };
        let halls = Party { mask: kinds::BUILDING, buildings: true, panel: Some(hall), ..CITIZENS };
        assert_eq!(decide(halls, None), Order::Rally { building: 4 });
        assert_eq!(decide(halls, Some(enemy)), Order::Rally { building: 4 }, "on a unit too");
        assert_eq!(decide(SOLDIERS, None), Order::WalkPoint, "the ground");
        assert_eq!(decide(SOLDIERS, Some(Target { frozen: true, ..enemy })), Order::WalkPoint);
        assert_eq!(decide(SOLDIERS, Some(Target { targetable: false, ..enemy })), Order::Nothing);
    }

    /// Over Waterloo's world: a fighting unit right-clicking a living unit of a slot its owner
    /// is at war with decides an attack and is given one; a unit of its own is not attacked.
    #[test]
    fn waterloo_enemies_are_attacked() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let scenario =
            root.join("game/campaigns/EETheBritish/scenarios/een1ve1s_the battle of waterloo.scn");
        if !scenario.exists() || !root.join("game/data/db").exists() {
            eprintln!("no game data; skipping");
            return;
        }
        let path = scenario.to_str().unwrap();
        let mut simulation = crate::sim::Sim::from_path(&root, path).unwrap();
        let world = simulation.world().unwrap();
        let fights = |u: &&game::units::Unit| {
            u.alive && u.owner > 0 && world.kind(u.owner, u.class).attack > 0.0
        };
        let (mine, theirs) = world
            .units()
            .iter()
            .filter(fights)
            .find_map(|m| {
                let enemy = world
                    .units()
                    .iter()
                    .filter(fights)
                    .find(|t| t.owner != m.owner && world.at_war(m.owner, t.owner))?;
                Some((*m, *enemy))
            })
            .expect("Waterloo has a war");
        let selected = [mine.id];
        let mask = kinds::of_selection(&world, &selected);
        let party = super::party(&world, (mine.owner, mask), &selected, Some(theirs.id));
        let enemy = super::target(&world, (mine.owner, mask), &selected, theirs.id).unwrap();
        assert!(enemy.war && !enemy.ours, "at war");
        assert_eq!(decide(party, Some(enemy)), Order::Attack);
        let action = super::action(&world, Order::Attack, mine.id, theirs.id);
        assert_eq!(
            action,
            Some(game::command::Action::Attack { unit: mine.id, target: theirs.id })
        );
        let own = super::target(&world, (mine.owner, mask), &selected, mine.id).unwrap();
        assert!(own.ours && own.selected, "our own, selected");
        assert_eq!(decide(party, Some(own)), Order::WalkPoint, "the selection's own: the click");
    }

    /// An empty selection gives nothing, whatever is under the cursor (00403cf1 returns before
    /// reading the target).
    #[test]
    fn an_empty_selection_sends_nothing() {
        let none = Party { count: 0, ..SOLDIERS };
        assert_eq!(decide(none, None), Order::Nothing);
        assert_eq!(decide(none, Some(Target { war: true, ..UNIT })), Order::Nothing);
    }

    /// A selection of buildings alone rallies only when the panel unit's class may set a rally
    /// point; with none, or one that cannot, nothing is sent, and a mixed selection that holds
    /// a building is not "buildings alone".
    #[test]
    fn buildings_rally_only_when_they_can() {
        let hall = Panel { id: 4, object: 0x23, rallies: true, heals: false };
        let halls = Party { mask: kinds::BUILDING, buildings: true, panel: Some(hall), ..CITIZENS };
        let wall = Panel { rallies: false, ..hall };
        assert_eq!(decide(Party { panel: Some(wall), ..halls }, None), Order::Nothing);
        assert_eq!(decide(Party { panel: None, ..halls }, None), Order::Nothing);
        let mixed = Party { mask: kinds::BUILDING | kinds::CITIZEN, ..halls };
        assert_eq!(decide(mixed, None), Order::WalkPoint, "a citizen among them");
        let building_fighters = Party { mask: kinds::SOLDIER, ..halls };
        assert_eq!(decide(building_fighters, None), Order::WalkPoint, "towers do not rally");
    }

    /// A unit a scenario holds that is not on the map is no frozen target: the walk is for a
    /// placed one only (`t.placed && t.frozen`), so a held, frozen one is still attacked.
    #[test]
    fn a_frozen_unit_off_the_map_is_still_a_target() {
        let enemy = Target { war: true, frozen: true, placed: false, ..UNIT };
        assert_eq!(decide(SOLDIERS, Some(enemy)), Order::Attack);
        assert_eq!(decide(SOLDIERS, Some(Target { placed: true, ..enemy })), Order::WalkPoint);
    }

    /// One of another player's that the first citizen may gather is gathered even when it is
    /// at peace; one's own non-building gets nothing, as the original's branch has it.
    #[test]
    fn what_may_be_gathered_wins_over_the_rest() {
        let tree = Target { gathered: true, world: true, stock: true, ..UNIT };
        assert_eq!(decide(CITIZENS, Some(tree)), Order::Gather, "at peace");
        let own_boat = Target { gathered: true, ours: true, building: false, ..UNIT };
        assert_eq!(decide(CITIZENS, Some(own_boat)), Order::Nothing);
        let own_mine = Target { gathered: true, ours: true, building: true, ..UNIT };
        assert_eq!(decide(SOLDIERS, Some(own_mine)), Order::Gather, "soldiers do not repair");
    }

    /// Over the world's stock a carrier rallies for every family but 0x12; an airport rallies
    /// for all; any other panel unit walks to the click, and a dead enemy is walked past.
    #[test]
    fn the_worlds_stock_rallies_planes_by_base_and_family() {
        let gold = Target { war: true, world: true, stock: true, ..UNIT };
        let carrier = Panel { id: 5, object: 0x7e, rallies: true, heals: false };
        let party = Party { panel: Some(carrier), ..SOLDIERS };
        assert_eq!(decide(party, Some(gold)), Order::Rally { building: 5 });
        assert_eq!(decide(party, Some(Target { family: 0x12, ..gold })), Order::WalkPoint);
        let airport = Panel { object: 0x42, ..carrier };
        let planes = Party { panel: Some(airport), ..SOLDIERS };
        assert_eq!(
            decide(planes, Some(Target { family: 0x12, ..gold })),
            Order::Rally { building: 5 }
        );
        let other = Panel { object: 0x10, ..carrier };
        assert_eq!(decide(Party { panel: Some(other), ..SOLDIERS }, Some(gold)), Order::WalkPoint);
    }

    /// The transports are looked for in the order helicopter, land, naval, Fortress: the mask
    /// names them by bit, and `CARRIERS` pairs each with its unit class (17, 16, 18, 29).
    #[test]
    fn the_carriers_are_tried_in_the_originals_order() {
        let classes: Vec<i32> = super::CARRIERS.iter().map(|(_, class)| *class).collect();
        assert_eq!(classes, [17, 16, 18, 29]);
        let bits: Vec<u32> = super::CARRIERS.iter().map(|(bit, _)| *bit).collect();
        assert_eq!(
            bits,
            [
                kinds::HELICOPTER_TRANSPORT,
                kinds::LAND_TRANSPORT,
                kinds::NAVAL_TRANSPORT,
                kinds::FORTRESS
            ]
        );
    }

    /// Shift on an order with no queued form (a rally, a walk to a unit's tile is a move) keeps
    /// every other action as it was, and a queued action is not queued again.
    #[test]
    fn shifting_twice_queues_once() {
        use game::command::{Action, Queued};
        let walk = Action::Move { unit: 1, goal: (2, 3) };
        let once = super::shifted(walk);
        assert_eq!(super::shifted(once), once);
        assert!(matches!(once, Action::Queue { order: Queued::Move { .. }, .. }));
    }
}
