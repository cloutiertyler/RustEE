//! The AI effects that make the computer players' groups (`notes/computer_players.md` 6.3):
//! Create AI Military Group (AI kind 1, `TriggerEffectCreateAIMilitaryGroup_005ab8be`) and
//! Build Object (AI kind 2, `TriggerEffectBuildObject_005ab55d`), and the one that lists their
//! combat managers' tasks, Modify AI Military Target (AI kind 0, 005ac03f,
//! `computer::tasks`). Every draw they make is made here, in the trigger pass and in the
//! original's order; the group each asks for is made at once by the computer players
//! (`computer::scenario_ai`), before the next player's draws.

use super::{Effect, Pick, Triggers};
use crate::computer::personnel::mobile_fighter;
use crate::computer::scenario_ai::{Order, Wanted, random_hostile};
use crate::computer::tasks::Place;
use crate::world::World;

/// The type filters an object's class comes from (`+0x2c`): 0 its unit type, 1 to 14 an epoch
/// (the player's land favorite stands for it), 15 to 70 a word of the criterion (`+0x1c`, the
/// filter less 14) nothing reads, 71 to 112 a unit kind (`+0x20`, the filter less 70), past 112
/// none.
const EPOCHS: core::ops::RangeInclusive<u32> = 1..=14;
const UNREAD: core::ops::RangeInclusive<u32> = 15..=70;
const KINDS: core::ops::RangeInclusive<u32> = 71..=112;
/// The modes of the two effects' tasks (`+0x2c`): kind 1 sets 2, kind 2 leaves the
/// constructor's 0 (00441fb3).
const MODE_GROUP: u8 = 2;
const MODE_BUILD: u8 = 0;

/// The unit of the world `id` names, when it is a complex one: what NeoEE's casts to
/// `EEComplexUnit` let through (0053b889, then 008a1940).
fn complex_unit<'w>(world: &'w World<'_>, id: u32) -> Option<&'w crate::units::Unit> {
    let unit = world.unit(id)?;
    assert_eq!(unit.id, id, "the unit asked for");
    assert!(usize::from(unit.class) < world.rules.classes.len(), "a known class");
    crate::units::is_complex(world.class_of(unit), unit.class).then_some(unit)
}

/// Build Object's place (`FUN_005ab55d`): a random point (`ResetTileToArea` 0047c879, its draws)
/// of `player`'s first town (`+0x7d0`'s first, location kind 5, `EETown::GetRandomPoint`
/// 004a6da1), else of the largest land area, else of the largest area of any kind
/// (`FindLargestAreaOfKind_00425db0` with 1, then 0; kind 1, `EEAIArea::GetRandomPoint`
/// 004115b4). The town found is kept in a local the next player's turn does not clear, so a
/// player without a town goes to the town of the one before it: `kept` is whose town that is.
#[allow(clippy::large_stack_arrays, reason = "a player's town tiles, no allocation")]
pub(super) fn first_town_or_area(
    world: &mut World<'_>,
    player: u8,
    kept: &mut Option<u8>,
) -> Option<(u16, u16)> {
    let mut towns = [crate::computer::towns::Town::default(); crate::computer::towns::TOWNS_MAX];
    if crate::computer::towns::towns(world, player, &mut towns) > 0 {
        *kept = Some(player);
    }
    if let Some(owner) = *kept {
        let mut points = [(0i32, 0i32); crate::computer::towns::POINTS_MAX];
        let count =
            crate::computer::towns::towns_with_points(world, owner, &mut towns, &mut points);
        assert!(count > 0, "the owner kept has a town");
        let point = crate::computer::towns::random_point(world, &towns[0], &points);
        return tile(world, point);
    }
    let area =
        largest_area(world, Some(crate::continents::LAND)).or_else(|| largest_area(world, None))?;
    let point = crate::computer::towns::area_random_point(world, area);
    assert!(area != 0, "an area");
    tile(world, point)
}

/// `FindLargestAreaOfKind` (00425db0): the area of `kind` with the most tiles, scanned from the
/// last id down, replaced only by one with strictly more (`+0x1c`, a signed compare), so the
/// first of the most is kept, as `computer::shore` reads it; with no kind (0), of any. Its id.
fn largest_area(world: &World<'_>, kind: Option<u8>) -> Option<u16> {
    let continents = world.continents();
    let mut best: Option<(u16, crate::continents::Area)> = None;
    for id in (1..=continents.count()).rev() {
        let Some(area) = continents.area(id) else { continue };
        let asked = kind.is_none_or(|kind| area.kind == kind);
        if asked && best.is_none_or(|(_, b)| area.tiles > b.tiles) {
            best = Some((id, *area));
        }
    }
    assert!(best.is_none_or(|(_, b)| kind.is_none_or(|k| b.kind == k)), "of the kind");
    assert!(continents.count() > 0 || best.is_none(), "areas to choose from");
    best.map(|(id, _)| id)
}

/// A point of the map as the task's tile, `None` off it.
fn tile(world: &World<'_>, (x, y): (i32, i32)) -> Option<(u16, u16)> {
    let side = world.map().side();
    let on = u32::try_from(x).is_ok_and(|x| x < side) && u32::try_from(y).is_ok_and(|y| y < side);
    let tile = on.then(|| (u16::try_from(x).ok(), u16::try_from(y).ok()));
    assert!(side <= u32::from(u16::MAX), "a map's side");
    match tile {
        Some((Some(x), Some(y))) => Some((x, y)),
        _ => None,
    }
}

impl Triggers<'_> {
    /// AI kinds 0, 1 and 2 for each computer player of the spec, from its last to its first
    /// (005ab8be, 005ab55d, 005ac03f), each player's effect making its own draws. As every
    /// effect, they ask the spec for one player (its third argument, 1): "every computer" is
    /// one drawn computer, and only "any computer" reaches them all.
    pub(super) fn ai_group_effect(&mut self, effect: &Effect, world: &mut World<'_>) {
        assert!(matches!(effect.kind, 0..=2), "the kinds walked from the last");
        let humans = self.setup.humans;
        let players = self.players(effect.players, world, Pick::One);
        let mut posted = 0u32;
        // Two locals the original sets once for all the players it walks: the town found, and
        // the flag a range of 0 to 0 raises.
        let mut town_owner = None;
        let mut unbounded = false;
        for player in (1u8..17).rev() {
            if players.mask >> player & 1 == 0 || humans >> player & 1 == 1 {
                continue;
            }
            if effect.kind == 0 {
                self.modify_target(effect, world, player);
                continue;
            }
            let order = if effect.kind == 1 {
                self.create_group(effect, world, (player, &mut unbounded))
            } else {
                self.build_object(effect, world, (player, &mut town_owner, &mut unbounded))
            };
            if let Some(order) = order {
                world.scenario_orders.post(order);
                posted += 1;
                let _ = world.form_scenario_groups();
            }
        }
        assert!(posted <= 16, "a group a player at most");
    }

    /// The area's location (`+0x120`, `GetArea_0056dfb7`), unless the anchor is unset or
    /// negative (`IsPointUnset_005aa1aa`, `IsPointNegative_005aa1bf`): the rectangle area made
    /// for it, the record whose `+0x78` is the area's `+0x64` (`crate::rectangle_areas`, its
    /// vector from the end; 005ab8be and 005ac03f alike), whatever the area's kind. Only an area
    /// with no width or no height has none, and is the continent at the anchor's tile
    /// (`GetAreaRecordAtTile` 0041c537, its id `+0x60`, location kind 1), none where the tile
    /// has no area.
    fn area_location(&self, area: u32, world: &World<'_>) -> Option<Place> {
        let area = self.storage.areas.get(crate::map::index(area))?;
        if area.unset() || area.negative() {
            return None;
        }
        if let Some(id) = world.rectangle_areas().of_scenario_area(area.id) {
            return Some(Place::Rectangle(id));
        }
        let continent = world.record_at((area.anchor_x, area.anchor_y));
        assert!(area.anchor_x >= 0 && area.anchor_y >= 0, "a set anchor");
        assert!(continent == 0 || world.continents().area(continent).is_some(), "an area");
        (continent != 0).then_some(Place::Area(continent))
    }

    /// A location's random point (`ResetTileToArea` 0047c879, its record's slot 8), as a tile.
    /// A rectangle drawn where no tile can be is taken to the grid's edge **[port]**: no file of
    /// the original's has one wholly off its map.
    fn place_point(world: &mut World<'_>, place: Place) -> Option<(u16, u16)> {
        let (x, y) = match place {
            Place::Area(id) => {
                let point = crate::computer::towns::area_random_point(world, id);
                return tile(world, point);
            }
            Place::Rectangle(id) => world.rectangle_random_point(id)?,
            Place::Other { .. } => unreachable!("a scenario's area is one of the two"),
        };
        let held = |at: i32| u16::try_from(at.clamp(0, i32::from(u16::MAX))).expect("clamped");
        assert!(world.map().side() <= u32::from(u16::MAX), "a map's side");
        assert!(world.map_tile((x, y)).is_none() || (x >= 0 && y >= 0), "a tile of the map");
        Some((held(x), held(y)))
    }

    /// The target from object `+0x124`: its list read as stored, not resolved again (`+0x1c`),
    /// walked from the back, each unit still living replacing the last, so the first of them,
    /// and the first listed when none lives (005abb58, 005ac03f).
    /// The list is a frozen object's members or a dynamic one's last listing
    /// (`Object::listing_room`).
    fn target_unit(&self, object: u32, world: &World<'_>) -> Option<u32> {
        let living = |id: &&u32| complex_unit(world, **id).is_some_and(|unit| unit.hit_points > 0);
        let members = self.object_members(object);
        let target = members.iter().find(living).or(members.first()).copied();
        assert!(target.is_none() || !members.is_empty(), "one of the object's");
        assert!(target.is_none() || object != 0, "object 0 lists nobody");
        target
    }

    /// Create AI Military Group (`FUN_005ab8be`) for one computer player: the task's location
    /// a random point of the area's rectangle or continent (`+0x189` set; `ResetTileToArea`
    /// 0047c879, its draw, made before the hostile player's) or its target from object `+0x124`;
    /// with no location, the target's tile and owner; with one, a hostile player drawn
    /// (`PickRandomHostilePlayer` 0047d99a). Against an enemy (`+0x18a`) the task is kind 2 with no
    /// target, 7 at a hostile target, else 1, and the strategy's mission 4, else 5. Each object
    /// listed (`+0x4`, from the back) is resolved (`EESMObject::Resolve` 005b5cae, its draws); one
    /// with units gives them, any other adds its count to the strategy's size and its class to the
    /// criteria ([`Self::want`]). The units kept are the player's mobile fighters, and the group is
    /// made when something is named or wanted and the target's owner is hostile as the task's kind
    /// asks (`FUN_0047067a`, `TargetOwnerMatchesHostility_004706de`). `+0x18b` is the strategy's
    /// favorites byte.
    fn create_group(
        &mut self,
        effect: &Effect,
        world: &mut World<'_>,
        (player, unbounded): (u8, &mut bool),
    ) -> Option<Order> {
        let (mut location, mut target, mut named) = (None, None, None);
        let mut rectangle = 0u16;
        if effect.ai_by_area {
            let place = self.area_location(effect.ai_area, world);
            location = place.and_then(|place| Self::place_point(world, place));
            if let Some(Place::Rectangle(id)) = place {
                rectangle = id;
            }
        } else {
            // The task aims at the first still living (`SetTargetUnit_00442246`); its place and
            // player come from that one's id, or the first listed's when all are dead.
            named = self.target_unit(effect.ai_object, world);
            target = named.filter(|id| complex_unit(world, *id).is_some_and(|u| u.hit_points > 0));
            // ORIGINAL BUG: the id 0 is read as no target (005abc54), so an order aimed at the
            // world's first unit takes neither its place nor its player.
            named = named.filter(|id| *id != 0);
        }
        let enemy = match (location, named.map(|id| complex_unit(world, id).copied())) {
            (None, None) => None,
            (None, Some(Some(unit))) => {
                // A building's low corner (`+0x1c`, `+0x20`), and a held unit's holder's.
                let (x, y) = crate::computer::attack_choice::position(world, &unit);
                location = Some((u16::try_from(x).unwrap_or(0), u16::try_from(y).unwrap_or(0)));
                Some(unit.owner)
            }
            // With a place, or a named unit the world lacks (005abc7a), a player is drawn.
            _ => Some(random_hostile(world, player)),
        };
        let owner = target.and_then(|t| world.unit(t)).map(|u| u.owner);
        let hostile = |owner: u8| owner != player && world.at_war(player, owner);
        let kind = match (effect.ai_attack, owner) {
            (true, _) if named.is_none() => 2,
            (true, Some(owner)) if hostile(owner) => 7,
            _ => 1,
        };
        let mut order = Order {
            player,
            mission: if effect.ai_attack { 4 } else { 5 },
            favorites: effect.ai_favorites,
            enemy: enemy.filter(|e| *e != player).unwrap_or(0),
            kind,
            mode: MODE_GROUP,
            rectangle,
            target,
            ..Order::EMPTY
        };
        for at in (0..usize::from(effect.ai_object_count)).rev() {
            let index = effect.ai_objects[at];
            if crate::map::index(index) >= self.storage.objects.len() {
                continue;
            }
            let (holds, listed) = self.resolve(index, world);
            if holds && listed > 0 {
                for at in 0..listed {
                    let position = self.storage.scratch[crate::map::index(at)];
                    let _ = order.add_unit(world.units()[crate::map::index(position)].id);
                }
                continue;
            }
            self.want(index, world, (&mut order, &mut *unbounded));
        }
        let mut kept =
            Order { units: [0; crate::computer::scenario_ai::UNITS_MAX], unit_count: 0, ..order };
        for id in &order.units[..usize::from(order.unit_count)] {
            if mobile_fighter(world, player, *id) {
                let _ = kept.add_unit(*id);
            }
        }
        if effect.ai_by_area {
            location?;
        }
        // The task's own point is (0, 0) until it is given one (0047c4e8).
        kept.point = location.unwrap_or((0, 0));
        let owner_holds = self.owner_matches(world, player, (effect.ai_by_area, owner), kind != 1);
        assert!(matches!(kind, 1 | 2 | 7), "the task kinds");
        (kept.asks() && owner_holds).then_some(kept)
    }

    /// Modify AI Military Target (`TriggerEffectModifyAIMilitaryTarget_005ac03f`) for one
    /// computer player: the location from area `+0x120` and the target from object `+0x124`,
    /// both whatever `+0x189` says. Adding (`+0x18c`) needs the target's owner hostile as
    /// `+0x18a` asks (`TargetOwnerMatchesHostility_004706de`, a location passing), then lists a
    /// task (`FUN_0046f3a6`), or with `+0x18a` lists it where nothing reads it
    /// (`FUN_0046f289`, `computer::tasks`); removing erases the last task at the target
    /// (`FUN_004716f9`, its sub-groups standing down), or with no target at the location's record
    /// (`FUN_004718ba`, without).
    fn modify_target(&mut self, effect: &Effect, world: &mut World<'_>, player: u8) {
        let place = self.area_location(effect.ai_area, world);
        // None is -1 here, so the world's first unit, whose id is 0, is a target to all but the
        // adds.
        let target = self.target_unit(effect.ai_object, world).filter(|id| *id != u32::MAX);
        let owner = target.and_then(|t| complex_unit(world, t)).map(|u| u.owner);
        assert!(usize::from(player) < crate::world::PLAYER_COUNT_MAX, "a player slot");
        let before = world.tasks.of(player).len();
        if !effect.ai_add {
            match target {
                Some(id) => {
                    let _ = crate::computer::tasks::remove_at_target(world, player, id);
                }
                None => {
                    let _ = crate::computer::tasks::remove_at_place(world, player, place);
                }
            }
            return;
        }
        let by_area = place.is_some();
        if !self.owner_matches(world, player, (by_area, owner), effect.ai_attack) {
            return;
        }
        if effect.ai_attack {
            crate::computer::tasks::draw_for_hostile(world, player, (target, place));
            return;
        }
        let added = crate::computer::tasks::add(world, player, (target, place));
        let after = world.tasks.of(player).len();
        assert!(!added || after == before + 1, "one task listed");
        assert!(added || after == before, "or none");
    }

    /// `TargetOwnerMatchesHostility_004706de` for the task: a location of an area passes (its
    /// record is a rectangle area or a continent, never a town, whose owner the original would
    /// test: see [`Self::area_location`]); a unit's passes
    /// when its owner is hostile and `hostile` is asked, or is not and it is not; nothing
    /// fails.
    fn owner_matches(
        &self,
        world: &World<'_>,
        player: u8,
        (by_area, owner): (bool, Option<u8>),
        hostile: bool,
    ) -> bool {
        if by_area {
            return true;
        }
        let Some(owner) = owner else { return false };
        let enemy = owner != player && world.at_war(player, owner);
        let matches = if hostile { enemy } else { !enemy || owner == 0 };
        assert!(player != 0, "a computer player's");
        matches
    }

    /// What an object without units adds to the strategy. Its count, drawn in its range, joins
    /// the strategy's size (`+0x28`), unless the range is 0 to 0, which empties the size and lets
    /// no later object's count change it (the flag `local_5`, kept for the players walked after
    /// too), so that the selector draws one. A criterion of kind 3 (`EECPUnitRequirement`) names
    /// its unit type when that class exists and the editor lists it (`+0x5f8`, 005abe9b), the
    /// player's land favorite for an epoch filter (a player without one names nobody), or a unit
    /// kind; a filter of 15 to 70 goes in a word the selector does not read, and past 112 there is no criterion. Only the first criterion
    /// counts (`selector::Strategy`), so the others are not kept.
    fn want(
        &mut self,
        index: u32,
        world: &mut World<'_>,
        (order, unbounded): (&mut Order, &mut bool),
    ) {
        assert!(crate::map::index(index) < self.storage.objects.len(), "an object of the storage");
        let object = self.storage.objects[crate::map::index(index)];
        if object.count_min == 0 && object.count_max == 0 {
            *unbounded = true;
            order.size = 0;
        } else {
            let (low, high) =
                (object.count_min.min(object.count_max), object.count_min.max(object.count_max));
            let drawn = super::effects::draw_range(world, low, high);
            if !*unbounded {
                order.size = order.size.saturating_add(u32::try_from(drawn).unwrap_or(0));
            }
        }
        let wanted = match object.type_filter {
            0 => {
                let classes = world.rules.classes;
                let known = classes.get(crate::map::index(object.unit_type));
                let listed = known.filter(|c| c.present && c.editor_listed);
                let class = listed.and(u16::try_from(object.unit_type).ok());
                class.map_or(Wanted::Empty, Wanted::Class)
            }
            filter if EPOCHS.contains(&filter) => {
                let [favorite, _, _] = world.favorites(order.player);
                favorite.map_or(Wanted::Nobody, Wanted::Class)
            }
            filter if UNREAD.contains(&filter) => Wanted::Nobody,
            filter if KINDS.contains(&filter) => {
                u8::try_from(filter - 70).map_or(Wanted::Nobody, Wanted::Kind)
            }
            _ => Wanted::Empty,
        };
        if order.wanted == Wanted::Empty {
            order.wanted = wanted;
        }
        assert!(order.player != 0, "a computer player's");
        assert!(object.type_filter <= 112 || wanted == Wanted::Empty, "past 112 nothing");
    }

    /// Build Object (`FUN_005ab55d`) for one computer player: the task goes to its first town
    /// (`+0x7d0`'s first), else the largest land or water area, at a hostile player drawn, kind
    /// 1, active; the strategy, mission 1 with favorites off, wants object `+0x124`'s count
    /// drawn in its range of its class. The location is a random point of the town or the area
    /// ([`first_town_or_area`]), drawn before the player. A town kept from the player walked
    /// before makes no group for one at war with its owner (`FUN_0047067a`, the town's owner
    /// `+0x68` hostile where the task's kind asks for a friend).
    fn build_object(
        &mut self,
        effect: &Effect,
        world: &mut World<'_>,
        (player, town_owner, unbounded): (u8, &mut Option<u8>, &mut bool),
    ) -> Option<Order> {
        let point = first_town_or_area(world, player, town_owner)?;
        let enemy = random_hostile(world, player);
        let mut order = Order { player, enemy, point, mode: MODE_BUILD, ..Order::EMPTY };
        if crate::map::index(effect.ai_object) < self.storage.objects.len() {
            self.want(effect.ai_object, world, (&mut order, unbounded));
        }
        assert!(order.unit_count == 0, "nothing named");
        assert!(order.mission == 1 && order.kind == 1, "a defence of the place");
        let hostile = town_owner.is_some_and(|o| o != player && world.at_war(player, o));
        (order.asks() && !hostile).then_some(order)
    }
}

#[cfg(test)]
mod tests {
    use super::{first_town_or_area, largest_area};
    use crate::world::tests::Fixture;

    /// Build Object's place: with no town, a random tile of the largest land area, drawn as
    /// `GetRandomPoint` draws it; with one, a point of the town; and a player without a town
    /// after one with a town goes to that one's (the local 005ab55d never clears).
    #[test]
    fn build_object_goes_to_a_random_point() {
        let mut fixture = Fixture::sized(32);
        fixture.players = 3;
        let mut world = fixture.world(7);
        let area = largest_area(&world, Some(crate::continents::LAND)).expect("land");
        assert_eq!(largest_area(&world, None), Some(area), "of any kind too");
        let mut kept = None;
        let before = world.random_state();
        let (x, y) = first_town_or_area(&mut world, 2, &mut kept).unwrap();
        assert_ne!(world.random_state(), before, "drawn");
        assert_eq!((world.map().area(u32::from(x), u32::from(y)), kept), (area, None));
        for (x, y) in [(20.5, 20.5), (28.5, 20.5), (20.5, 28.5)] {
            world.spawn(2, 4, x, y, None).unwrap();
        }
        for player in [2, 1] {
            let (x, y) = first_town_or_area(&mut world, player, &mut kept).unwrap();
            assert!(x >= 20 && y >= 20 && (x - 20) + (y - 20) <= 8, "({x}, {y}) in the town");
            assert_eq!(kept, Some(2), "player 2's town, for player 1 too");
        }
    }
}
