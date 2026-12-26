//! Running effects (`FUN_005ad29b`; `notes/triggers.md` 4): on objects' units, on players, on
//! triggers, and the presentation left to the view.

use super::conditions::{ATTRIBUTE_SLOTS, VARIABLES};
use super::extra::{Change, Extra};
use super::placement::Placed;
use super::{CREATE_COUNT_MAX, Effect, Event, EventKind, Outcome, Pick, Triggers};
use crate::player_records::TRIBUTE_IDS;
use crate::world::World;

/// Object kind 7's behaviours (`+0x15c`): explore, stop, lock and unlock, patrol the unit's
/// town, and the six stances.
const EXPLORE: u32 = 0;
const STOP: u32 = 1;
const LOCK: u32 = 2;
const UNLOCK: u32 = 3;
const PATROL_TOWN: u32 = 4;
const STANCES: core::ops::RangeInclusive<u32> = 5..=10;

/// The players' classes one effect may change by its object's units: more than the classes one
/// map holds, each of every player.
const CLASSES_MAX: usize = 4096;

impl Effect {
    /// Whether the port simulates this effect, or hands it to the view as presentation.
    pub(super) fn supported(&self) -> bool {
        let supported = match self.category {
            0 | 3 | 4 => true,
            // Object kinds 5, 7, 8 and 12 run only the orders, behaviours and attributes the
            // port has (`notes/trigger_object_effects.md`).
            1 => {
                matches!(self.kind, 0..=4 | 9..=11)
                    // Kind 5's orders 0 to 6 and the casts on a unit (7 on), `toward`'s.
                    || self.kind == 5
                    // Kind 6 walks, patrols, unloads and casts; 3, 5 and 6 do nothing there.
                    || self.kind == 6
                    || self.kind == 7
                        && (self.behaviour <= PATROL_TOWN || STANCES.contains(&self.behaviour))
                    || self.kind == 8 && crate::attributes::PORTED.contains(&self.attribute)
                    || self.kind == 12 && crate::attributes::PORTED_CLASS.contains(&self.attribute)
            }
            // Resources past the stockpiles, the population cap, the scenario variables and the
            // statistics and tributes the port keeps are not read yet (the computer's 10).
            2 => {
                matches!(self.kind, 0..=3 | 5..=11)
                    || self.kind == 4
                        && (self.resource <= 6
                            || self.resource == POPULATION
                            || VARIABLES.contains(&self.resource)
                            || TRIBUTE_IDS.contains(&self.resource)
                            || statistic_row(self.resource, self.resource_operation).is_some())
            }
            5 => true,
            // AI kinds 0 (the task list), 1 and 2 (groups), 3 (nothing), 4 (toggles), 5
            // (variables) and 6 (favorites).
            6 => matches!(self.kind, 0..=6),
            _ => false,
        };
        assert!(self.category != 0 || supported);
        assert!(
            !(supported && self.category == 1 && self.kind == 8)
                || crate::attributes::PORTED.contains(&self.attribute),
            "a ported attribute"
        );
        assert!(self.category != 6 || matches!(self.kind, 0..=6) == supported, "AI kinds");
        supported
    }
}

/// The AI variables of the buildings, whose changes are kept for a saved game
/// (`TriggerEffectSetAIVariable_005b0581`, cases 30 to 42).
const BUILDING_VARIABLES: core::ops::RangeInclusive<u32> = 30..=42;

/// Object kind 7 on one unit (`EESMEffect::SetObjectBehaviour` 005b1826): explore, stop, or
/// take stance row `behaviour − 5` of the behaviours (`DAT_008d2044[behaviour − 5]` into
/// `+0x208`, the dbunitbehavior records by position: scout, stand ground, guard, harass,
/// cautious, aggressive in the user's file, `notes/actions.md`), each as its owner orders it; or lock (2) or unlock (3) the unit and its
/// gate's parts 1 and 3 (`+0x33c`), as the lock order does but whoever owns it; or patrol its
/// town (4: the town it stands in or nearest it, that town's patrol group and its point nearest
/// the unit, nothing without one; `World::patrol_town`), frozen or not, as the code tests no
/// freeze. Units without hit points are passed by, and an unscripted unit (which keeps no
/// goal in the port) patrols nothing **[port]**.
fn behave(world: &mut World<'_>, position: u32, behaviour: u32) {
    let unit = world.units()[crate::map::index(position)];
    if unit.hit_points == 0 {
        return;
    }
    match behaviour {
        EXPLORE => world.order_explore(unit.owner, unit.id, true),
        STOP => world.order_stop(unit.owner, unit.id),
        LOCK | UNLOCK => world.set_locked(position, behaviour == LOCK),
        PATROL_TOWN => {
            if unit.action != 0 {
                let _ = world.patrol_town(position);
            }
        }
        stance => {
            let row = u8::try_from(stance - 5).expect("a stance row");
            assert!(row <= 5, "one of the six stances");
            world.order_behavior(unit.owner, unit.id, row);
        }
    }
    assert!(behaviour <= PATROL_TOWN || STANCES.contains(&behaviour), "ported");
    assert!(world.unit(unit.id).is_some(), "the unit stays in the world");
}

impl Triggers<'_> {
    /// Runs effect `index`, queued by a trigger whose cinematic flag is `cinematic`
    /// (`EESMEffect::Execute` 005ad29b, its second argument).
    pub(super) fn execute(
        &mut self,
        index: u32,
        cinematic: bool,
        world: &mut World<'_>,
        events: &mut dyn FnMut(Event),
    ) {
        let effect = self.storage.effects[crate::map::index(index)];
        let mut emit =
            |players: u32, kind: EventKind| events(Event { effect: index, players, kind });
        if !effect.supported() {
            emit(0, EventKind::Unsupported);
            return;
        }
        match effect.category {
            1 => self.object_effect((index, &effect), world, &mut emit),
            2 => self.player_effect((index, &effect), world, &mut emit),
            3 => self.trigger_effect(&effect),
            4 => {
                // Messages go to the players of their spec, queued for the person's label, and
                // on-screen text to those of its own, picked with the same draws whoever sees it
                // (005a23f6 for both); a sound and a scenario text to everyone.
                let players = match effect.kind {
                    2 => self.queue_dialog(index, cinematic, world),
                    3 => self.players(effect.media_players, world, Pick::One).mask,
                    _ => 0,
                };
                emit(players, EventKind::Shown);
            }
            6 => self.ai_effect((index, &effect), world),
            5 => match effect.kind {
                // The speed is set whether or not a cinematic was already on, and the step with
                // it through the speed's listener (`EEWorld` slot 11 → `SetTimeStep`). A
                // setting past the editor's range (a speed no step takes) leaves the speed
                // **[port]**.
                4 => {
                    self.start_cinematic(world);
                    let speed = super::cinematic_speed(effect.speed_setting);
                    if (crate::time::SPEED_MIN..=crate::time::SPEED_MAX).contains(&speed) {
                        world.set_speed(speed);
                    }
                }
                // Not while a message shows or waits: the effect stays queued and tries again
                // on the next pass (`SetPendingEffectFlag_005a437b`).
                5 if self.talking() => self.keep_queued(index),
                // Applied once the pass's queue is walked (`Triggers::end_cinematic`).
                5 => self.scene.end_asked = self.cinematic,
                2 => self.trigger_calamity(&effect, world),
                // The graphic effect's draws and resolution; the view draws it.
                3 => {
                    self.graphic_effect(&effect, world);
                    emit(0, EventKind::Shown);
                }
                // The hour and the day's cycle are the world's (`crate::day`); the view relights
                // the scene from them.
                0 => {
                    world.set_hour(effect.speed_setting);
                    emit(0, EventKind::Shown);
                }
                1 => {
                    world.set_day_cycle(effect.cycle_setting != 0);
                    emit(0, EventKind::Shown);
                }
                // The weather on or off by the effect's `+0x188` (`crate::environment`).
                6 => world.set_weather(effect.weather),
                _ => emit(0, EventKind::Shown),
            },
            _ => assert_eq!(effect.category, 0, "unsupported categories return above"),
        }
        assert!(effect.supported());
    }

    /// Category 1: effects on the units an object resolves to.
    fn object_effect(
        &mut self,
        (index, effect): (u32, &Effect),
        world: &mut World<'_>,
        emit: &mut dyn FnMut(u32, EventKind),
    ) {
        assert_eq!(effect.category, 1);
        match effect.kind {
            0 => self.create(effect, world),
            6 => self.object_to_area(effect, world),
            5 => self.order_toward(effect, world),
            12 => self.class_effect((index, effect), world),
            3 | 4 => self.destroy(effect, world),
            9 => self.change_owner(effect, world),
            10 => {
                self.rename((index, effect), world);
                emit(0, EventKind::Shown);
            }
            11 => {
                self.face(effect, world);
                emit(0, EventKind::Shown);
            }
            kind => {
                let (_, listed) = self.resolve(effect.object, world);
                // Read after the resolve, which freezes an object that is not dynamic.
                let frozen = self
                    .storage
                    .objects
                    .get(crate::map::index(effect.object))
                    .is_some_and(|object| object.frozen);
                for at in 0..listed {
                    let position = self.storage.scratch[crate::map::index(at)];
                    let unit = world.units()[crate::map::index(position)];
                    let skipped = if kind == 8 {
                        // `EESMEffect::SetObjectAttribute` (005b1c37..005b1c4d) passes over a
                        // listed unit only when the object is frozen, the unit has no hit
                        // points and its class is no tree (`+0x619`): a dynamic object's
                        // bodies and a felled tree are changed.
                        frozen && unit.hit_points == 0 && !world.class_of(&unit).is_tree
                    } else {
                        // `0 < +0x3c` for these (005af0bb, 005b1826).
                        !unit.alive || unit.hit_points == 0
                    };
                    if skipped {
                        continue;
                    }
                    match kind {
                        1 | 2 => {
                            // Freezing holds it from deletion; thawing lets it go
                            // (`FreezeObject_005af0bb`, `crate::deletion`).
                            world.freeze(position, kind == 1);
                            world.hold_from_deletion(position, kind == 1);
                        }
                        7 => behave(world, position, effect.behaviour),
                        8 => world.change_attribute(
                            position,
                            effect.attribute,
                            (effect.attribute_operation, effect.attribute_value),
                            effect.attribute_percent,
                        ),
                        _ => {}
                    }
                }
                assert!(matches!(kind, 1 | 2 | 7 | 8), "the kinds walked here");
                assert!(listed <= u32::try_from(self.storage.scratch.len()).unwrap_or(u32::MAX));
            }
        }
    }

    /// Object kind 0 (`EESMEffect::CreateObjectUnits_005acd49`). An object with no members
    /// (or a dynamic one) makes a count drawn between its minimum and maximum (always a draw):
    /// each time, the owner spec names its player (one, drawn, as effects name them), the
    /// object picks a class (`PickUnitClass_005b636a`, with its draw) and a place
    /// (`PickTargetPoint_005b65a5`, with its draws), and the unit is made there, finished; a
    /// non-dynamic object then holds the units it made. An object with members makes one unit
    /// of each living member's class, all for the first member found's owner. A unit made for
    /// an object with an attribute test takes a value that passes it (`creation_value`).
    pub(super) fn create(&mut self, effect: &Effect, world: &mut World<'_>) {
        let Some(object) = self.storage.objects.get(crate::map::index(effect.object)).copied()
        else {
            return;
        };
        let fresh = !object.frozen;
        let count = if fresh {
            let drawn = draw_range(world, object.count_min, object.count_max);
            u32::try_from(drawn).unwrap_or(0)
        } else {
            object.members.count
        };
        let first_owner = (!fresh).then(|| self.first_member_owner(&object, world)).flatten();
        // The point `PickTargetPoint` leaves (`local_10`, `local_c`), from the tile (0, 0);
        // `None` is the unset point, off the map.
        let (mut made, mut last) = (0u32, Some((0i32, 0i32)));
        assert!(count <= CREATE_COUNT_MAX, "an effect makes {count}, {CREATE_COUNT_MAX} at most");
        for iteration in 0..count {
            let owners = if fresh {
                self.players(object.owner_players, world, Pick::One).mask
            } else {
                first_owner.map_or(0, |owner| 1u32 << owner)
            };
            for owner in (0u8..17).filter(|p| owners >> p & 1 == 1) {
                let class = if fresh {
                    self.pick_unit_class(effect.object, world)
                } else {
                    let id =
                        self.storage.members[crate::map::index(object.members.first + iteration)];
                    world.unit(id).filter(|u| u.alive && u.hit_points > 0).map(|u| u.class)
                };
                let Some(class) = class.filter(|c| present(world, *c)) else { continue };
                let Some(placed) = self.pick_target_point(&object, class, true, world) else {
                    continue;
                };
                let corner = match placed {
                    Placed::Tile(tile) => Some(tile),
                    Placed::Kept => last,
                    // Made at the unset point, off the map (`CreateUnitAtTile` 0061ed60).
                    Placed::Unset => None,
                };
                last = corner;
                let Some(position) = make(world, owner, class, corner) else { continue };
                launch(world, position, corner);
                // One whose class keeps mana starts with all of it (005acd49 writes `+0x2d0` from
                // stats `+0x148`), where one trained starts with none.
                let mana = world.kind(owner, class).mana_maximum;
                if mana > 0 {
                    world.units[crate::map::index(position)].mana = mana;
                }
                // Its player and then the world take it in now (005acd49 calls the player's slot 1
                // with 0 and 1, then 0053b8ac), not at the tick's end, so the trigger's next
                // effect finds it: a transport made and sent off by one trigger.
                world.place_foundation(owner);
                if object.attribute_test != 0
                    && crate::attributes::PORTED.contains(&object.attribute)
                {
                    let value = creation_value(world, &object);
                    let change = (2, unsigned(value));
                    world.change_attribute(
                        position,
                        object.attribute,
                        change,
                        object.attribute_percent,
                    );
                }
                if fresh {
                    let most = self.storage.scratch.len();
                    let at = crate::room::place("units made", crate::map::index(made), most);
                    self.storage.scratch[at] = position;
                    made += 1;
                }
            }
        }
        if fresh && made > 0 && !object.dynamic {
            self.freeze::<0>(effect.object, made, world);
        }
        assert!(made <= count.saturating_mul(17), "a unit a player a time");
        assert!(
            !fresh
                || made == 0
                || object.dynamic
                || self.storage.objects[crate::map::index(effect.object)].frozen
        );
    }

    /// The owner of the first member that is still in the world, as `CreateObjectUnits` takes
    /// it for every unit an object with members makes.
    fn first_member_owner(&self, object: &super::Object, world: &World<'_>) -> Option<u8> {
        let members = &self.storage.members[object.members.range()];
        let owner = members.iter().find_map(|id| world.unit(*id)).map(|u| u.owner);
        assert!(members.len() == crate::map::index(object.members.count), "the span");
        owner
    }

    /// Object kind 12 (`FUN_005b1b4c` → `FUN_005b80ff`): a class attribute changed per player.
    /// An object with no tests beyond its owners and type and no parent changes, for each
    /// player of its owner spec (one, drawn, as effects name them), the class it stands for
    /// (`PickUnitClass_005b636a`, with its draw); any other object is resolved, and each distinct class and owner among its living
    /// units is changed once.
    pub(super) fn class_effect(&mut self, (index, effect): (u32, &Effect), world: &mut World<'_>) {
        let Some(object) = self.storage.objects.get(crate::map::index(effect.object)).copied()
        else {
            return;
        };
        if !object.frozen
            && object.area_test == 0
            && object.attribute_test == 0
            && object.selection_test == 0
            && object.proximity_test == 0
            && object.action_test == 0
            && object.visibility_test == 0
            && object.parent == 0
        {
            for owner in self.players(object.owner_players, world, Pick::One).iter() {
                if let Some(class) = self.pick_unit_class(effect.object, world) {
                    self.change_class((index, effect), (owner, class), world);
                }
            }
            return;
        }
        let (_, listed) = self.resolve(effect.object, world);
        assert!(crate::map::index(listed) <= self.storage.scratch.len(), "listed in the scratch");
        let mut done = [(u8::MAX, 0u16); CLASSES_MAX];
        let mut count = 0usize;
        for at in 0..listed {
            let position = self.storage.scratch[crate::map::index(at)];
            let unit = world.units()[crate::map::index(position)];
            let pair = (unit.owner, unit.class);
            // `0 < +0x3c` (005b1b4c).
            let stands = unit.alive && unit.hit_points > 0;
            if !stands || done[..count].contains(&pair) {
                continue;
            }
            crate::room::push("classes an effect changes", &mut done, &mut count, pair);
            self.change_class((index, effect), pair, world);
        }
        assert!(count <= done.len(), "a bounded list of classes");
        assert!(effect.kind == 12, "class attributes only");
    }

    /// Changes one player's class by `effect` and keeps the copy a saved game runs again
    /// (`SetUnitClassAttribute_005b80ff`).
    fn change_class(
        &mut self,
        (index, effect): (u32, &Effect),
        (owner, class): (u8, u16),
        world: &mut World<'_>,
    ) {
        let (attribute, operation) = (effect.attribute, effect.attribute_operation);
        let change = (operation, effect.attribute_value);
        let percent = effect.attribute_percent;
        let before = self.extras;
        let changed = world.change_class_attribute((owner, class), attribute, change, percent);
        if let Some(amount) = changed {
            let change = Change::Class { owner, class, attribute, operation, amount };
            self.record(Extra { effect: index, change });
        }
        assert!(changed.is_some() || self.extras == before, "only a change is kept");
        assert!(class != 0, "a class of the rules");
    }

    /// Category 6 (`notes/computer_players.md` 6), for the computer players of the spec: kind 4
    /// sets AI toggle `ai_toggle` (`FUN_005b16ef`), kind 6 names the land, sea and air favorites
    /// (`FUN_005b152a`, `World::name_favorites`); kind 5 sets
    /// an AI variable (`FUN_005b0581`, `crate::computer::variables`), walking the players in
    /// order; kind 3 does nothing, as the original's does.
    pub(super) fn ai_effect(&mut self, (index, effect): (u32, &Effect), world: &mut World<'_>) {
        // Kinds 0, 1 and 2 walk the spec's players from the last (`triggers::ai`).
        if matches!(effect.kind, 0..=2) {
            self.ai_group_effect(effect, world);
            return;
        }
        let humans = self.setup.humans;
        for player in self.players(effect.players, world, Pick::One).iter() {
            if humans >> player & 1 == 1 || player == 0 {
                continue;
            }
            match effect.kind {
                5 => {
                    let values = crate::computer::variables::Values {
                        first: signed(effect.ai_land),
                        second: signed(effect.ai_second),
                        float: f32::from_bits(effect.ai_float_bits),
                    };
                    let base = i32::try_from(self.setup.difficulty).unwrap_or(i32::MAX);
                    let difficulty = world.ai_variables.difficulty(player, base);
                    let now = world.now_milliseconds();
                    let at = (difficulty, now);
                    let _ = world.ai_variables.set(player, effect.ai_variable, values, at);
                    let _ = world.retime_attacks();
                    if BUILDING_VARIABLES.contains(&effect.ai_variable) {
                        self.record(Extra { effect: index, change: Change::Player { player } });
                    }
                }
                // Toggle 0, Active, through `SetActive` (0043f3e7).
                4 if effect.ai_toggle == 0 => world.set_computer_active(player, effect.ai_on),
                4 if effect.ai_toggle < 8 => {
                    let bit = 1u8 << effect.ai_toggle;
                    let toggles = &mut world.ai_toggles[usize::from(player)];
                    *toggles = if effect.ai_on { *toggles | bit } else { *toggles & !bit };
                    assert!(effect.ai_toggle < 8, "one of the eight toggles");
                    assert_eq!(world.ai_toggle(player, bit), effect.ai_on, "the toggle as set");
                }
                6 => {
                    world.name_favorites(player, [effect.ai_land, effect.ai_second, effect.object]);
                }
                _ => {}
            }
        }
        assert!(effect.category == 6, "AI effects");
        assert!(matches!(effect.kind, 3..=6), "the kinds walked here");
    }

    /// Victory (kind 0) or defeat (kind 2) for `player` (`EESMEffect::Execute` 005ad29b): a
    /// player still in the game (`+0x467` clear) takes the result (`SetGameResult` 0055bcea)
    /// and is marked out (`EEWorld::MarkPlayerOut` 0052e2b7, forced for a victory), which ends
    /// a cinematic playing (`EndCinematic`), applied once the pass's queue is walked as game
    /// kind 5's end is. Then a computer player, in or out, stops (`SetActive(0)` 0043f3e7,
    /// its Active toggle).
    fn mark_out(&mut self, victory: bool, player: u8, world: &mut World<'_>) {
        assert!(player != 0, "the world neither wins nor loses");
        assert!(world.player(player).is_some(), "a player in the game's slots");
        if !world.out(player) {
            if self.outcomes[usize::from(player)] == Outcome::Playing {
                self.scene.end_asked |= self.cinematic;
            }
            world.conclude_by_trigger(player, if victory { 1 } else { 2 });
        }
        if world.is_computer(player) {
            world.set_computer_active(player, false);
        }
        assert!(world.out(player), "out of the game");
    }

    /// Category 2: effects on each player of a spec: victory, defeat, diplomacy, resources,
    /// technology, civilization points (6), and whole-map sight on (9) or off (10).
    pub(super) fn player_effect(
        &mut self,
        (index, effect): (u32, &Effect),
        world: &mut World<'_>,
        emit: &mut dyn FnMut(u32, EventKind),
    ) {
        assert_eq!(effect.category, 2);
        let players = self.players(effect.players, world, Pick::One);
        for player in players.iter() {
            if matches!(effect.kind, 0 | 2) && player != 0 && world.player(player).is_some() {
                self.mark_out(effect.kind == 0, player, world);
            }
            match effect.kind {
                // The world (slot 0) is not playing, so it neither wins nor loses.
                0 if player != 0 => self.outcomes[usize::from(player)] = Outcome::Won,
                2 if player != 0 => self.outcomes[usize::from(player)] = Outcome::Lost,
                3 => {
                    // Resolved for each player in turn, so a drawn spec names each its own
                    // (005aea13 case 3).
                    let others = self.players(effect.other_players, world, Pick::One);
                    for other in others.iter() {
                        // Through the ordered path (`FUN_0052d5d7`), teams and all.
                        world.change_stance(player, other, effect.stance == 1 && other != player);
                        // A computer player no longer at war then has its groups stand by.
                        if effect.stance != 1 && other != player {
                            crate::computer::groups::stand_by(world, player, other);
                        }
                    }
                }
                4 => {
                    resource(world, player, effect);
                    if effect.resource == POPULATION {
                        // The copy sets the bonus to what it came to, with the share the set
                        // takes off again (`DAT_009183d4`).
                        let amount = world.population_setting(player);
                        let change = Change::Population { player, amount };
                        self.record(Extra { effect: index, change });
                    }
                }
                5 => {
                    let grant = effect.tech_grant;
                    let _ = i32::try_from(effect.tech_id)
                        .map(|id| world.trigger_tech(player, id, grant));
                    if world.player(player).is_some() {
                        self.record(Extra { effect: index, change: Change::Whole });
                    }
                }
                6 => world.add_civilization_points(player, effect.civilization_points),
                // The original also refreshes the local player's view of the map.
                9 | 10 => world.set_sees_all(player, effect.kind == 9),
                11 => self.trigger_flare(effect, world, player),
                _ => {}
            }
        }
        match effect.kind {
            0 => emit(players.mask, EventKind::Won),
            2 => emit(players.mask, EventKind::Lost),
            1 | 7..=11 => emit(players.mask, EventKind::Shown),
            _ => {}
        }
        assert!(players.mask >> 17 == 0);
    }

    /// Player kind 11 for `player` (`EESMEffect::Execute` 005aea13): with `+0x18f` set, a flare
    /// at the centre of the effect's area; clear, the effect's object is resolved
    /// (`EESMObject::Resolve` 005b5cae, again for each player) and the flare goes to the tile
    /// of the first unit it lists, living or not, or of its transport when it is aboard. No
    /// unit listed or a tile off the map, no flare.
    fn trigger_flare(&mut self, effect: &Effect, world: &mut World<'_>, player: u8) {
        let side = world.map().side();
        let tile = if effect.flare_at_area {
            let index = effect.place_area;
            let present = crate::map::index(index) < self.storage.areas.len();
            let centre = present.then(|| self.centre_tile(index, world));
            centre
                .and_then(|(x, y)| Some((u32::try_from(x).ok()?, u32::try_from(y).ok()?)))
                .filter(|&(x, y)| x < side && y < side)
        } else {
            let (_, listed) = self.resolve(effect.place_object, world);
            let first = (listed > 0).then(|| self.storage.scratch[0]);
            first.map(|position| world.units()[crate::map::index(position)]).and_then(|unit| {
                // A unit held by anything but a transport (an airport's) has no holder the port
                // keeps, so no tile **[gap]**.
                let holder = match unit.ferry {
                    crate::transport::Ferry::Carried { transport } if unit.held => {
                        world.unit(transport).copied()
                    }
                    _ => Some(unit).filter(|u| !u.held),
                };
                holder.map(|h| h.tile()).filter(|t| t.0 < side && t.1 < side)
            })
        };
        if let Some(tile) = tile {
            world.raise_trigger_flare(player, tile);
        }
        assert_eq!(effect.kind, 11, "a flare");
        assert!(tile.is_none_or(|t| t.0 < side && t.1 < side), "on the map");
    }

    /// Category 3: turn a trigger on or off, or set or clear its has-fired flag.
    fn trigger_effect(&mut self, effect: &Effect) {
        assert_eq!(effect.category, 3);
        let count = crate::map::index(self.triggers);
        let Some(trigger) =
            self.storage.triggers[..count].get_mut(crate::map::index(effect.trigger))
        else {
            return;
        };
        match effect.kind {
            0 => {
                trigger.active = true;
                trigger.hold_start_ms = 0;
            }
            1 => trigger.active = false,
            2 => trigger.fired = true,
            3 => trigger.fired = false,
            _ => {}
        }
        assert!(effect.kind > 1 || trigger.active == (effect.kind == 0));
    }
}

/// The resource index of the population cap (`FUN_005ac7f5`'s 8; `notes/economy.md` 1.2).
pub(super) const POPULATION: u32 = 8;

/// The statistic row resource `resource` past 30 writes with `operation` (`FUN_005ac7f5`'s
/// default case, read from the disassembly at 005acaa1): a set (operation 0) reports row
/// `resource − 30`, an add or subtract raises row `resource − 29`, one past the row the player
/// attribute of the same id reads. `None` past the rows, or for a row the port does not keep.
fn statistic_row(resource: u32, operation: u32) -> Option<u8> {
    let row = resource.checked_sub(if operation == 0 { 30 } else { 29 })?;
    let row = u8::try_from(row).ok().filter(|_| resource > 30)?;
    let kept = usize::from(row) < crate::statistics::STATISTIC_COUNT
        && crate::statistics::KEPT & (1 << row) != 0;
    assert!(!kept || row >= 1, "row 0 is never kept");
    kept.then_some(row)
}

/// Player kind 4 (`FUN_005ac7f5`): set, add or subtract an amount: 0 a random stockpile (a
/// draw), 1 all five, 2 to 6 one, 8 the population cap, 11 to 20 a scenario variable, 21 to 30
/// a tribute record (`crate::player_records`), past 30 a statistic ([`statistic_row`]).
fn resource(world: &mut World<'_>, player: u8, effect: &Effect) {
    let statistic = statistic_row(effect.resource, effect.resource_operation);
    assert!(
        effect.resource <= 6
            || effect.resource == POPULATION
            || VARIABLES.contains(&effect.resource)
            || TRIBUTE_IDS.contains(&effect.resource)
            || statistic.is_some(),
        "other resources are unsupported"
    );
    let amount = i32::from_ne_bytes(effect.resource_amount.to_ne_bytes());
    let delta = if effect.resource_operation == 2 { amount.wrapping_neg() } else { amount };
    if let Some(row) = statistic {
        let value = u32::from_ne_bytes(delta.to_ne_bytes());
        if effect.resource_operation == 0 {
            world.report_statistic(player, row, value);
        } else {
            world.raise_statistic(player, row, value);
        }
        return;
    }
    if TRIBUTE_IDS.contains(&effect.resource) {
        world.change_tribute(player, effect.resource, effect.resource_operation == 0, delta);
        return;
    }
    if VARIABLES.contains(&effect.resource) {
        let slot = effect.resource - VARIABLES.start();
        world.change_variable(player, slot, effect.resource_operation == 0, delta);
        return;
    }
    if effect.resource == POPULATION {
        assert!(effect.resource > 6, "the cap is not one of the stockpiles");
        world.change_population(player, effect.resource_operation == 0, delta);
        return;
    }
    let attributes = match effect.resource {
        0 => {
            let drawn = world.random_integer(2, 6);
            drawn..=drawn
        }
        1 => 2..=6,
        one => one..=one,
    };
    for attribute in attributes {
        let slot = ATTRIBUTE_SLOTS[crate::map::index(attribute)];
        assert!((2..crate::world::STOCKPILE_SLOTS).contains(&slot), "a resource slot");
        let stockpile = &mut world.player_state_mut(player).stockpile[slot];
        *stockpile =
            if effect.resource_operation == 0 { delta } else { stockpile.wrapping_add(delta) };
    }
}

/// `RandomIntInRange_005531c2(low, high)` for any order of its bounds, as the original computes
/// it: the draw times `high + 1 − low` plus `low`, stored as `f32`, rounded to nearest, and
/// `high + 1` folded back to `high`. One draw, even for equal bounds.
pub(super) fn draw_range(world: &mut World<'_>, low: u32, high: u32) -> i32 {
    let (low, high) = (signed(low), signed(high));
    let span = f64::from(high) + 1.0 - f64::from(low);
    let fraction = world.random_quotient().double();
    #[allow(clippy::cast_possible_truncation, reason = "stored as f32, as the original does")]
    let stored = (fraction * span + f64::from(low)) as f32;
    let rounded = crate::scalar::round_ties_even(stored.clamp(-1.0e9, 1.0e9));
    let drawn = if rounded == high.wrapping_add(1) { high } else { rounded };
    assert!(span.abs() < 1.0e10, "a span of words");
    assert!(fraction <= 1.0, "a fraction");
    drawn
}

/// The value a made unit takes for its object's attribute test (`SetUnitAttribute_005b8823`
/// with the range's bounds and whether the test is "outside"): a draw between the bounds when
/// the upper one is not 0, else the lower; for "outside", replaced by a draw in `0..=low`, or
/// as a percentage one in `0..=low + 100 − high` moved past the range.
fn creation_value(world: &mut World<'_>, object: &super::Object) -> i32 {
    let (low, high) = (object.attribute_low, object.attribute_high);
    let mut value = if high != 0 { draw_range(world, unsigned(low), unsigned(high)) } else { low };
    if object.attribute_test == 2 {
        value = if object.attribute_percent {
            let room = if unsigned(high) > 100 { 0 } else { 100 - high };
            let drawn = draw_range(world, 0, unsigned(room.wrapping_add(low)));
            if drawn >= low {
                drawn.wrapping_add(1).wrapping_add(high.wrapping_sub(low))
            } else {
                drawn
            }
        } else {
            draw_range(world, 0, unsigned(low))
        };
    }
    assert!(object.attribute_test != 0, "only for an attribute test");
    value
}

/// Whether `class` is a class of the rules that units are made of.
fn present(world: &World<'_>, class: u16) -> bool {
    world.rules.classes.get(usize::from(class)).is_some_and(|c| c.present)
}

/// Makes a unit of `class` for `owner` with its footprint's low corner on `corner`: a building
/// centred on its footprint, finished, as a foundation the original completes at once
/// (`SetConstructionFinished_005eff65`); anything else on the tile's centre, as the class's
/// slot 12 (`CreateUnitAtTile` 0061ed60) takes the point truncated (`_ftol` at 005ad07b) and
/// adds half a tile to each, but for the ships' and the submarines' own slot 12. With no corner
/// (the unset point) the unit is made off the map, the half tile not added. The unit's slot, or
/// `None` when it cannot be made. A flier's turn is its caller's (`launch`).
pub(super) fn make(
    world: &mut World<'_>,
    owner: u8,
    class: u16,
    corner: Option<(i32, i32)>,
) -> Option<u32> {
    let kind = world.rules.classes[usize::from(class)];
    world.player(owner)?;
    let Some(corner) = corner else {
        // A building made there is finished as any, but its owner's `OnUnitGained` (the
        // eviction and the towns) is not followed off the map **[gap]**.
        let id = world.spawn_made_off_map(owner, class).ok()?;
        let position = world.index_of(id);
        assert!(position.is_some_and(|at| world.units[crate::map::index(at)].held), "held");
        return position;
    };
    let ship = crate::units::AFLOAT.contains(&kind.unit_class);
    #[allow(clippy::cast_precision_loss, reason = "a tile and a footprint")]
    let half = if crate::units::is_building(&kind) {
        kind.tile_size.clamp(1, 16) as f32 * 0.5
    } else if ship || crate::submerged::submerged(kind.unit_class) {
        // The submarines' own slot 12 (006087d4, `crate::submerged_depth`) and the ships'
        // (00607173) add no half tile: one made on a tile stands on its corner.
        0.0
    } else {
        0.5
    };
    #[allow(clippy::cast_precision_loss, reason = "a tile of the map")]
    let at = (corner.0 as f32 + half, corner.1 as f32 + half);
    let id = world.spawn_made(owner, class, at).ok()?;
    if ship {
        // Their slot 12 turns the ship nowhere (00607173), where the land units' turns to π.
        let turned = world.face(id, 0.0);
        assert!(turned, "the unit just made");
    }
    // A building is then finished (`SetConstructionFinished(1, 0, 1)`), and its owner's
    // `OnUnitGained` moves the units off its footprint (`crate::eviction`).
    world.gain_finished(id);
    let position = world.index_of(id);
    assert!(position.is_some(), "a unit just made is in the world");
    assert!((0.0..=8.0).contains(&half), "inside its footprint");
    position
}

/// What `CreateObjectUnits` (005acd49, 005ad0a5 to 005ad16c) does to the unit it made at `position`
/// when its class flies (`class+0x5d4` bit 0, the air animals too): its flight time is its owner's
/// for the class (`+0x28c` from stats `+0x130`), where a bird made any other way has none, and its
/// transformation is turned level (`SetOrientationYPR(yaw, 0, 0)`, then
/// `CommitTransformation_005f043b`, which on the tile it already has does no more than copy it) to
/// a yaw reckoned from `corner`, the point `PickTargetPoint_005b65a5` gave, not the tile's centre
/// where it stands. The orientation it keeps apart (`+0x188` to `+0x190`) stays as `CreateUnitAtTile`
/// (0061ed60) wrote it: π, tilted with the ground. The rounds it also gives (`+0x2e4` from
/// `class+0x5a0`) every made unit has.
fn launch(world: &mut World<'_>, position: u32, corner: Option<(i32, i32)>) {
    let unit = world.units[crate::map::index(position)];
    if !crate::flight::flies(world.class_of(&unit).unit_class) {
        return;
    }
    let unset = (crate::stood::UNSET, crate::stood::UNSET);
    #[allow(clippy::cast_precision_loss, reason = "a tile of the map, or the unset one")]
    let (x, y) = corner.map_or(unset, |(x, y)| (x as f32, y as f32));
    // The map's `+0x1816fc`, the side of the square its diamond lies in, halved.
    #[allow(clippy::cast_precision_loss, reason = "a map's side")]
    let middle = world.map().side() as f32 * 0.5;
    // ORIGINAL BUG: the point's x less its y, where the middle less its y was meant (005ad0fd).
    let (east, north) = crate::turrets::normalized(middle - x, x - y);
    let yaw = rts_engine::trig::arc_tan2(-east, north).store();
    world.units[crate::map::index(position)].flight_milliseconds =
        world.kind(unit.owner, unit.class).flight_milliseconds;
    world.orientation_written(position, yaw, (0.0, 0.0));
    let turned = &world.units[crate::map::index(position)];
    assert!(turned.held_tilt == Some((0.0, 0.0)), "level, whatever the ground");
    assert!(turned.kept_yaw.is_some(), "a flier steers by the orientation it was made with");
}

/// A word's bits as unsigned, as the original reuses them.
pub(super) fn unsigned(value: i32) -> u32 {
    u32::from_ne_bytes(value.to_ne_bytes())
}

/// A word's bits as signed, as the original reuses them.
pub(super) fn signed(value: u32) -> i32 {
    i32::from_ne_bytes(value.to_ne_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Behaviour 4 (`FUN_005b1826`): a soldier near its player's town of two Town Centers,
    /// whose points the set-up made, patrols the town's group from the point nearest it, frozen
    /// or not (the code tests no freeze); a soldier of nature, which has no town, gets nothing; the
    /// town's points are counted once in the original's checksum.
    #[test]
    fn behaviour_4_patrols_the_units_town() {
        let tweak = |fixture: &mut crate::world::tests::Fixture| {
            let point = usize::from(crate::start::PATH_POINT);
            fixture.classes.resize(point + 1, crate::classes::Class::default());
            fixture.classes[point].present = true;
            fixture.classes[point].hit_points = 1;
            fixture.classes[4].unit_class = 2;
        };
        crate::behavior::tests::with_script_and(0, tweak, |world| {
            world.spawn(1, 4, 5.5, 5.5, None).unwrap();
            world.spawn(1, 4, 11.5, 5.5, None).unwrap();
            world.load_towns();
            let chunk: [u8; 0] = [];
            assert_eq!(world.set_up_players(&chunk), 2, "two points");
            let term = world.patrol_points_term();
            let near = world.spawn(1, 1, 10.5, 7.5, None).unwrap();
            let lone = world.spawn(0, 1, 6.5, 7.5, None).unwrap();
            let near_index = world.index_of(near).unwrap();
            world.freeze(near_index, true);
            behave(world, near_index, PATROL_TOWN);
            let crate::behavior::Target::Patrol { group, point, .. } =
                world.unit(near).unwrap().order_goal().target
            else {
                panic!("a patrol");
            };
            let chain = world.patrols[usize::from(group)];
            assert!(chain.town && chain.closed && chain.count == 2, "the town's loop");
            // The nearest point is the eastern Town Center's.
            // Why the nearest and not the one after it: `DispatchGoal` (005dd463, its 0x1f4d branch)
            // pushes the goal's clone (its slot 4) and enters 8020, 0x1f54. The clone
            // (`EEUGPatrol::Clone` 00615588) is made at `PreviousPoint` (00552879) of the goal's
            // point, round the closed loop the western one, and 8020 takes `NextPoint` (0055274c)
            // of that: the goal's own point, the eastern.
            let points = world.patrols.points(group);
            assert!(points[usize::from(point)].tile.0 > 8, "the eastern Town Center's");
            let lone_index = world.index_of(lone).unwrap();
            behave(world, lone_index, PATROL_TOWN);
            assert!(!world.unit(lone).unwrap().goal.is_some(), "no town, no patrol");
            assert_eq!(world.patrol_points_term(), term, "counted once, as town points");
        });
    }
}
