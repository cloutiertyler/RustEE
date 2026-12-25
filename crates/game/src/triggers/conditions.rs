//! Evaluating conditions (`FUN_005aa80b`) and resolving objects, the saved unit queries most
//! conditions and effects work through (`FUN_005b5cae`; `notes/triggers.md` 3 and 5).

use super::{CHAIN_DEPTH_MAX, Condition, Object, Pick, Players, Span, Triggers};
use crate::units::Unit;
use crate::world::World;

/// Which stockpile slot a player attribute or resource id names (`FUN_005ac7f5`: 2 is
/// +0xb00, 3 +0xb04, 4 +0xafc, 5 +0xaf8, 6 +0xb08 from the stockpile at +0xaf0), so 2 stone,
/// 3 gold, 4 wood, 5 food, 6 iron; the tutorial's condition names agree for 4 and 5.
pub(super) const ATTRIBUTE_SLOTS: [usize; 7] = [0, 0, 4, 5, 3, 2, 6];

const _: () = assert!(ATTRIBUTE_SLOTS[5] == 2, "attribute 5 is food");

/// The player attribute and resource ids of the ten scenario variables (`EEPlayer+0xa44`):
/// `GetPlayerAttribute_005aacc4` reads word `id − 11`, `TriggerChangeResource_005ac7f5` writes it.
pub(super) const VARIABLES: core::ops::RangeInclusive<u32> = 11..=20;

const _: () = assert!(20 - 11 + 1 == crate::world::VARIABLE_COUNT, "a variable per id");

/// Whether the port reads player attribute `attribute` as the original does
/// (`GetPlayerAttribute_005aacc4`): 0 to 7, 8 (the population cap), 9 (the units in the
/// player's list), 10 (a computer player's difficulty), the scenario variables, the tribute records (21 to 30), and the statistics
/// the port keeps (`attribute − 30`, `crate::statistics::KEPT`).
fn read_attribute(attribute: u32) -> bool {
    let statistic = attribute
        .checked_sub(30)
        .filter(|id| crate::map::index(*id) < crate::statistics::STATISTIC_COUNT)
        .is_some_and(|id| crate::statistics::KEPT & (1 << id) != 0);
    let tribute = crate::player_records::TRIBUTE_IDS.contains(&attribute);
    let read = attribute <= DIFFICULTY || VARIABLES.contains(&attribute) || tribute || statistic;
    assert!(!statistic || attribute >= crate::statistics::FIRST_ATTRIBUTE, "past the counters");
    read
}

impl Condition {
    /// Whether the port simulates this condition; one it does not is false.
    pub(super) fn supported(&self) -> bool {
        let supported = match self.kind {
            0 | 1 | 3 | 4 | 5 => true,
            2 => {
                read_attribute(self.attribute)
                    && (!self.compare_players || read_attribute(self.other_attribute))
            }
            6 => true,
            // The chat buffer (`crate::chat`), for a text the port keeps whole.
            7 => !self.chat.too_long,
            _ => false,
        };
        assert!(self.kind != 0 || supported);
        assert!(self.kind != 7 || supported != self.chat.too_long, "chat within the needle");
        supported
    }
}

impl Object {
    /// Whether the port simulates every test this object makes on a unit by itself: the tests
    /// a frozen object still applies to its members. A proximity test also needs its other
    /// object simulated ([`Triggers::tests_simulated`]).
    pub(super) fn tests_supported(&self) -> bool {
        let attribute = self.attribute_test == 0 || unit_attribute_read(self.attribute);
        let supported = self.area_test <= 2 && attribute;
        assert!(!supported || self.area_test <= 2);
        assert!(!supported || self.attribute_test == 0 || unit_attribute_read(self.attribute));
        supported
    }

    /// Whether the port simulates the whole query by itself: the candidates and the tests.
    pub(super) fn supported(&self) -> bool {
        let supported = self.tests_supported();
        assert!(!supported || self.area_test <= 2, "areas are in or out");
        assert!(!supported || self.tests_supported(), "its tests too");
        supported
    }
}

impl Triggers<'_> {
    /// Evaluates a condition; a missing one is false.
    pub(super) fn condition(&mut self, index: u32, world: &mut World<'_>) -> bool {
        let Some(condition) = self.storage.conditions.get(crate::map::index(index)).copied() else {
            return false;
        };
        if !condition.supported() {
            return false;
        }
        assert!(condition.kind <= 7, "only kinds 0 to 7 are supported");
        let holds = match condition.kind {
            0 => true,
            1 => self.resolve(condition.object, world).0,
            2 => self.attribute_holds(&condition, world),
            3 => self.research_holds(&condition, world),
            4 => self.trigger_holds(&condition),
            5 => self.diplomacy_holds(&condition, world),
            6 => self.game_holds(&condition, world),
            7 => world.chat().contains(&condition.chat),
            _ => unreachable!("unsupported kinds are false above"),
        };
        assert!(condition.kind != 0 || holds, "kind 0 always holds");
        holds
    }

    /// An epoch reached (ids below 14), or a tech researched.
    fn research_holds(&mut self, condition: &Condition, world: &mut World<'_>) -> bool {
        let players = self.players(condition.players, world, Pick::Every);
        let wanted = condition.epoch_or_tech;
        let position = i32::try_from(wanted)
            .ok()
            .and_then(|id| world.rules.techs.binary_search_by_key(&id, |t| t.id).ok())
            .and_then(|at| u16::try_from(at).ok());
        let epoch = wanted < u32::from(crate::techs::EPOCH_COUNT);
        let holds = players.test(|player| {
            let state = world.player(player).expect("specs name players in the game");
            if epoch {
                u32::from(state.epoch) >= wanted
            } else {
                position.is_some_and(|at| world.researched(player, at))
            }
        });
        assert!(!holds || players.mask != 0, "tests over nobody fail");
        assert!(!holds || epoch || position.is_some(), "an unknown tech is never researched");
        holds
    }

    /// Another trigger's active flag, or its has-fired flag; true when testing neither.
    fn trigger_holds(&self, condition: &Condition) -> bool {
        let Some(trigger) = self.trigger(condition.trigger) else { return false };
        let holds = if condition.test_active {
            trigger.active
        } else if condition.test_fired {
            trigger.fired
        } else {
            true
        };
        assert!(condition.test_active || condition.test_fired || holds);
        assert!(condition.trigger < self.triggers, "found triggers are in range");
        holds
    }

    /// The stance of each player of the spec toward each player of the other, 1 war and 0 peace
    /// (`EESMCondition::Evaluate` 005aa80b case 5, 005aa916 to 005aa9c6). The other spec is
    /// resolved afresh, with its draws, for every player walked; a player counts among its own
    /// others, at peace with itself (the constructor, 0055731c), and others that name nobody
    /// fail. An any-spec of others holds when one has the stance. Any other holds when all do,
    /// but as built only for the first player walked: the flag that carries the result along is
    /// cleared for each player and set again only at the first of the first player's others
    /// (005aa987), so it fails for every later player.
    pub(super) fn diplomacy_holds(&mut self, condition: &Condition, world: &mut World<'_>) -> bool {
        let players = self.players(condition.players, world, Pick::Every);
        let war = condition.stance.min(1) == 1;
        let mut holds = false;
        for (rank, player) in players.iter().enumerate() {
            let others = self.players(condition.other_players, world, Pick::Every);
            let mut same = others.iter().map(|other| world.at_war(player, other) == war);
            let passed = if others.any {
                same.any(|same| same)
            } else {
                rank == 0 && others.mask != 0 && same.all(|same| same)
            };
            holds = passed && (players.any || rank == 0 || holds);
            if players.any && holds {
                break;
            }
        }
        assert!(condition.stance.min(1) <= 1);
        assert!(!holds || players.mask != 0, "tests over nobody fail");
        holds
    }

    /// The clock within a window of seconds, the hour from a bound on, and the difficulty;
    /// each test made only while the ones before it hold (`FUN_005aa80b` case 6). The window
    /// (read in the disassembly at 005aab9e) multiplies the clock by 0.001f (`DAT_00826808`) on
    /// the stack, unrounded, and compares it with the bounds loaded as 64-bit integers, so a
    /// clock of exactly the end's thousand milliseconds is past it (0.001f is a little more
    /// than a thousandth); the product of two `f32`s is exact in `f64`. The hour test
    /// (005aabee) holds when `World::hour` is at least `+0x74`, compared unsigned (`sbb; inc`:
    /// the decompiler's `1 - (hour < bound)`).
    pub(super) fn game_holds(&self, condition: &Condition, world: &World<'_>) -> bool {
        let seconds = f64::from(self.clock_ms) * f64::from(MILLISECONDS_TO_SECONDS);
        let in_window = !condition.test_window
            || (f64::from(condition.window_start_seconds) <= seconds
                && seconds <= f64::from(condition.window_end_seconds));
        let hour = !condition.test_hour || world.hour() >= condition.hour_bound;
        let difficulty =
            !condition.test_difficulty || condition.difficulty == self.setup.difficulty;
        assert!(seconds >= 0.0);
        assert!(condition.test_window || in_window);
        in_window && hour && difficulty
    }

    /// Resolves an object into the scratch storage as unit positions (`FUN_005b5cae`):
    /// returns whether it holds and how many units it lists.
    pub(super) fn resolve(&mut self, index: u32, world: &mut World<'_>) -> (bool, u32) {
        let (holds, listed) = self.resolve_in::<0>(index, world);
        assert!(crate::map::index(listed) <= self.storage.scratch.len(), "listed in the scratch");
        assert!(listed == 0 || crate::map::index(index) < self.storage.objects.len());
        (holds, listed)
    }

    /// Resolves an object into its list at `LEVEL`: the scratch storage (0), or for the object a
    /// proximity test names in the middle of another query, the nearby storage (1) and, for
    /// one that object's own proximity test names, the deeper storage (2). The original
    /// resolves that object from inside the outer resolution (`FUN_005b599a`), as deep as the
    /// objects chain; here each level is its own instance with its own list, and the chain
    /// stops at [`PROXIMITY_DEPTH`] (the campaigns go two deep).
    ///
    /// A frozen object lists its living members (and its bodies, when it names a dying or
    /// decaying action or they are trees, class `+0x619`), dropping the rest for good, and
    /// holds when
    /// any of them passes its tests (its owner and type no longer matter, and neither does its
    /// minimum). Any other object is queried: it holds when it matches at least its minimum,
    /// and then lists at most its maximum: the matches shuffled and truncated, as the original
    /// does (`EESMObject::Resolve` 005b5cae: `RandomShuffle_00440311` over every match, one
    /// draw for each match after the first, then the list cut to `+0x38`; traced on NeoEE,
    /// `notes/parity.md` 7.12). Fewer than the minimum list nothing, with no draw. A listing
    /// freezes the object unless it is dynamic.
    pub(super) fn resolve_in<const LEVEL: u8>(
        &mut self,
        index: u32,
        world: &mut World<'_>,
    ) -> (bool, u32) {
        let Some(object) = self.storage.objects.get(crate::map::index(index)).copied() else {
            return (false, 0);
        };
        if object.frozen {
            let listed = self.living_members::<LEVEL>(index, world);
            let mut holds = false;
            if self.tests_simulated_in::<LEVEL>(&object) {
                for at in 0..listed {
                    let position = self.list::<LEVEL>()[crate::map::index(at)];
                    let unit = world.units()[crate::map::index(position)];
                    // A member behind another in a chain (`+0x1cc`, a gate's parts) stays in the
                    // list and never holds (005b5f9b).
                    if unit.container == 0 && self.tests::<LEVEL>(&object, &unit, world) {
                        holds = true;
                        break;
                    }
                }
            }
            assert!(!holds || listed > 0, "a member passed");
            assert!(listed <= object.members.count, "members are listed at most once");
            return (holds, listed);
        }
        let mut chain = [0u32; CHAIN_DEPTH_MAX];
        let depth = self.chain(index, &mut chain);
        if depth == 0 || chain[..depth].iter().any(|at| !self.link_simulated::<LEVEL>(*at)) {
            return (false, 0);
        }
        // The parents resolve first, each in full, the outermost before the others
        // (005b5d7a: `Resolve` on the parent, whose list the child then copies and filters).
        // An object naming a dying action admits the dead to its parents' tests too.
        let mut listed = 0u32;
        for link in (0..depth).rev() {
            let dead = chain[..=link].iter().any(|at| {
                DYING_ACTIONS.contains(&self.storage.objects[crate::map::index(*at)].action)
            });
            listed = self.resolve_link::<LEVEL>(chain[link], (listed, dead), world);
        }
        assert!(listed <= object.count_max, "lists are truncated to the maximum");
        (listed > 0, listed)
    }

    /// Whether link `at` of a chain can be resolved: a frozen parent gives its members
    /// whatever it tests, any other object needs its own tests simulated.
    fn link_simulated<const LEVEL: u8>(&self, at: u32) -> bool {
        let object = &self.storage.objects[crate::map::index(at)];
        let simulated = object.frozen || self.tests_simulated_in::<LEVEL>(object);
        assert!(simulated || !object.frozen, "a frozen object gives its members");
        assert!(LEVEL <= PROXIMITY_DEPTH, "a level of the chain");
        simulated
    }

    /// One object of a chain (`EESMObject::Resolve` 005b5cae), its parent's units being the
    /// first `from` of `LEVEL`'s list; returns how many that list holds after it. `dead` when
    /// it or a child of it names a dying or decaying action.
    ///
    /// A frozen parent gives its members. Any other: the units of the players its owner spec
    /// names, in that spec's order and each in its player's list's order (`+0x450`), or with a
    /// parent the parent's that they own, whose class it takes; fewer than its minimum list
    /// nothing, before any test; those passing its tests stay, and fewer than the minimum list
    /// nothing again; the rest are shuffled and cut to its maximum, and freeze it unless it is
    /// dynamic.
    fn resolve_link<const LEVEL: u8>(
        &mut self,
        index: u32,
        (from, dead): (u32, bool),
        world: &mut World<'_>,
    ) -> u32 {
        let object = self.storage.objects[crate::map::index(index)];
        if object.frozen {
            return self.frozen_parent::<LEVEL>(&object, dead, world);
        }
        let players = self.players(object.owner_players, world, Pick::Every);
        let candidates = if object.parent == 0 {
            self.list_owned::<LEVEL>(&object, players, world)
        } else {
            let list = self.list::<LEVEL>();
            let mut kept = 0usize;
            for at in 0..crate::map::index(from) {
                let unit = world.units()[crate::map::index(list[at])];
                let owned = players.mask >> unit.owner & 1 == 1;
                if owned && super::types::qualifies(world, &object, unit.class) {
                    list[kept] = list[at];
                    kept += 1;
                }
            }
            u32::try_from(kept).expect("no more than before")
        };
        if object.listing_room > 0 {
            self.storage.objects[crate::map::index(index)].members.count = 0;
        }
        if candidates < object.count_min {
            return 0;
        }
        let mut matched = 0u32;
        for at in 0..candidates {
            let position = self.list::<LEVEL>()[crate::map::index(at)];
            let unit = world.units()[crate::map::index(position)];
            // A part of a chain (a gate's, an airport's) is in a container (`+0x1cc`).
            let keeps_body = dead || world.class_of(&unit).is_tree;
            let lives = unit.alive && !unit.spent();
            let kept = (lives || (keeps_body && !unit.deleted)) && unit.container == 0;
            if kept && self.tests::<LEVEL>(&object, &unit, world) {
                self.list::<LEVEL>()[crate::map::index(matched)] = position;
                matched += 1;
            }
        }
        if matched == 0 || matched < object.count_min {
            return 0;
        }
        self.shuffle_listed::<LEVEL>(matched, world);
        let listed = matched.min(object.count_max);
        if listed > 0 && !object.dynamic {
            self.freeze::<LEVEL>(index, listed, world);
        }
        if object.listing_room > 0 {
            self.keep_listing::<LEVEL>(index, listed, world);
        }
        assert!(listed <= matched && matched <= candidates, "only candidates are kept");
        assert!(listed <= object.count_max, "cut to the maximum");
        listed
    }

    /// The members of `object`, a frozen parent, still in the world, in their order. `Resolve`
    /// runs on it too: its tests are asked of its members up to the first that passes, for
    /// their draws, and drop none.
    fn frozen_parent<const LEVEL: u8>(
        &mut self,
        object: &Object,
        dead: bool,
        world: &mut World<'_>,
    ) -> u32 {
        assert!(object.frozen, "a frozen object");
        let mut listed = 0u32;
        let mut passed = !self.tests_simulated_in::<LEVEL>(object);
        for at in object.members.range() {
            let Some(position) = world.index_of(self.storage.members[at]) else { continue };
            let unit = world.units()[crate::map::index(position)];
            if unit.deleted || crate::map::index(listed) >= self.list::<LEVEL>().len() {
                continue;
            }
            self.list::<LEVEL>()[crate::map::index(listed)] = position;
            listed += 1;
            let keeps_body = dead || world.class_of(&unit).is_tree;
            if !passed && (unit.alive && !unit.spent() || keeps_body) && unit.container == 0 {
                passed = self.tests::<LEVEL>(object, &unit, world);
            }
        }
        assert!(listed <= object.members.count, "each member once at most");
        listed
    }

    /// Lists the units of `players` whose class `object` takes, player by player in the spec's
    /// order, each player's in its list's order; returns how many. No draw. Units past the
    /// list's room are left out **[port: the original's vector grows; the app's holds the
    /// whole table]**.
    fn list_owned<const LEVEL: u8>(
        &mut self,
        object: &Object,
        players: Players,
        world: &World<'_>,
    ) -> u32 {
        let list = self.list::<LEVEL>();
        let mut count = 0usize;
        for player in players.iter() {
            for at in world.owner_list(player) {
                let unit = &world.units()[crate::map::index(at)];
                if count < list.len() && super::types::qualifies(world, object, unit.class) {
                    list[count] = at;
                    count += 1;
                }
            }
        }
        assert!(count <= list.len(), "within the list");
        assert!(count == 0 || players.mask != 0, "somebody's units");
        u32::try_from(count).expect("a bounded table")
    }

    /// `RandomShuffle_00440311` over the first `count` listed units: for each `i` from 1, a
    /// swap with `FUN_005531c2(0, i)` (`FUN_0042f2cc`). Matches past the list's room are not
    /// kept, so they are neither drawn for nor shuffled **[gap: the original's vector grows]**.
    fn shuffle_listed<const LEVEL: u8>(&mut self, count: u32, world: &mut World<'_>) {
        let before = world.random_state();
        for i in 1..count {
            let j = world.random_below(i + 1);
            self.list::<LEVEL>().swap(crate::map::index(i), crate::map::index(j));
        }
        assert!(count <= u32::try_from(self.list::<LEVEL>().len()).unwrap_or(0), "in the list");
        assert!(count > 1 || world.random_state() == before, "one or none: no draw");
    }

    /// The list a resolution at `LEVEL` writes: the scratch, the nearby or the deeper storage.
    fn list<const LEVEL: u8>(&mut self) -> &mut [u32] {
        let list = match LEVEL {
            0 => &mut *self.storage.scratch,
            1 => &mut *self.storage.nearby,
            _ => &mut *self.storage.deeper,
        };
        assert!(LEVEL <= PROXIMITY_DEPTH, "a level of the chain");
        assert!(u32::try_from(list.len()).is_ok(), "positions in a list are counted in u32");
        list
    }

    /// The object and its parents, up to the first frozen parent, written to `chain`; how many,
    /// or 0 for a chain longer than [`CHAIN_DEPTH_MAX`], which keeps nothing.
    fn chain(&self, index: u32, chain: &mut [u32; CHAIN_DEPTH_MAX]) -> usize {
        let mut current = index;
        for depth in 0..CHAIN_DEPTH_MAX {
            let Some(object) = self.storage.objects.get(crate::map::index(current)) else {
                return 0;
            };
            chain[depth] = current;
            if object.frozen || object.parent == 0 {
                assert_eq!(chain[0], index, "the object itself first");
                return depth + 1;
            }
            current = object.parent;
        }
        assert_ne!(current, 0, "the walk follows only non-zero parents");
        0
    }

    /// The object's tests on one unit, in the original's order (`FUN_005b5cae`): its current
    /// action, its attribute within or outside a range, whether the test players have it
    /// selected, whether they see it, in or not in its area, then near or not near another
    /// object's units. The selection test's players are named (with any draws) for every unit
    /// that reaches the tests, as in the original; the visibility test's only for a unit still
    /// kept.
    fn tests<const LEVEL: u8>(
        &mut self,
        object: &Object,
        unit: &Unit,
        world: &mut World<'_>,
    ) -> bool {
        assert!(self.tests_simulated_in::<LEVEL>(object));
        let mut keep = true;
        if object.action_test != 0 {
            let doing = current_action(unit) == object.action;
            keep = doing == (object.action_test == 1);
        }
        if keep && object.attribute_test != 0 {
            let value = unit_attribute(world, unit, object.attribute, object.attribute_percent);
            let within = (object.attribute_low..=object.attribute_high).contains(&value);
            keep = within == (object.attribute_test == 1);
        }
        if object.selection_test != 0 {
            let players = self.players(object.test_players, world, Pick::Every);
            let wanted = object.selection_test == 1;
            keep = keep && players.iter().all(|p| world.selects_or_views(p, unit.id) == wanted);
        }
        // A unit already dropped is not tested for visibility, so its players are not named.
        if keep && object.visibility_test != 0 {
            let players = self.players(object.test_players, world, Pick::Every);
            let wanted = object.visibility_test == 1;
            keep = players.iter().all(|p| visible(world, unit, p) == wanted);
        }
        if !keep {
            return false;
        }
        // `EESMArea::ContainsUnit`: an area with no anchor holds the units off the map. A
        // missing area fails both tests.
        let area = self.storage.areas.get(crate::map::index(object.area));
        let passes = match object.area_test {
            0 => true,
            1 => area.is_some_and(|a| a.contains_unit(world, unit)),
            _ => area.is_some_and(|a| !a.contains_unit(world, unit)),
        };
        assert!(object.area_test <= 2);
        if !passes || object.proximity_test == 0 {
            return passes;
        }
        assert!(LEVEL < PROXIMITY_DEPTH, "the deepest object tests no proximity");
        let near = self.near::<LEVEL>(object, unit, world);
        near.is_some_and(|near| near == (object.proximity_test == 1))
    }

    /// Whether a unit stands near any unit the object's proximity object lists, which is
    /// resolved now, for this unit (`FUN_005b599a`); `None` when there is no such object,
    /// which fails the test either way. A unit off the map is near nothing, and is not
    /// resolved for. Members off the map and the unit itself are passed over; a body still in
    /// the world is not. The other object resolves one level below `LEVEL`, into that level's
    /// list.
    fn near<const LEVEL: u8>(
        &mut self,
        object: &Object,
        unit: &Unit,
        world: &mut World<'_>,
    ) -> Option<bool> {
        assert!(LEVEL < PROXIMITY_DEPTH, "a level with one below it");
        let other = object.proximity_object;
        if crate::map::index(other) >= self.storage.objects.len() {
            return None;
        }
        if unit.held {
            return Some(false);
        }
        let (_, listed) = match LEVEL {
            0 => self.resolve_near::<1>(other, world),
            _ => self.resolve_near::<2>(other, world),
        };
        let at = world.index_of(unit.id).expect("a tested unit is in the world");
        let mut near = false;
        for slot in 0..listed {
            let position = match LEVEL {
                0 => self.list::<1>()[crate::map::index(slot)],
                _ => self.list::<2>()[crate::map::index(slot)],
            };
            let member = world.units()[crate::map::index(position)];
            if member.id == unit.id || member.held {
                continue;
            }
            if close(world, (position, &member), (at, unit), object.proximity_mode) {
                near = true;
                break;
            }
        }
        assert!(!near || listed > 0, "near a listed unit");
        assert!(!unit.held, "units off the map are near nothing");
        Some(near)
    }

    /// Resolves the object a proximity test or a placement names, and lists its units as their
    /// walks find them: `FUN_005b599a`, `FUN_005b5af3` and `PickTargetPoint_005b65a5` go over
    /// the object's list itself and pass over only an id no longer in the world, so a frozen
    /// object's dead member is among them until it is deleted, whatever its tests say. Returns
    /// whether the object holds (which only a placement asks) and how many units are listed.
    pub(super) fn resolve_near<const LEVEL: u8>(
        &mut self,
        index: u32,
        world: &mut World<'_>,
    ) -> (bool, u32) {
        assert!(LEVEL > 0, "a list below the query's own");
        let was_frozen =
            self.storage.objects.get(crate::map::index(index)).is_some_and(|o| o.frozen);
        let (holds, listed) = self.resolve_in::<LEVEL>(index, world);
        if !was_frozen {
            return (holds, listed);
        }
        let standing = self.members_in_world::<LEVEL>(index, world);
        assert!(standing >= listed, "the living and the bodies");
        (holds, standing)
    }

    /// Lists every member of a frozen object still in the world, the dead too, into `LEVEL`'s
    /// list, in their order; returns how many.
    pub(super) fn members_in_world<const LEVEL: u8>(
        &mut self,
        index: u32,
        world: &World<'_>,
    ) -> u32 {
        let object = self.storage.objects[crate::map::index(index)];
        assert!(object.frozen, "a frozen object's");
        let mut listed = 0u32;
        for at in object.members.range() {
            let Some(position) = world.index_of(self.storage.members[at]) else { continue };
            if world.units()[crate::map::index(position)].deleted {
                continue;
            }
            if let Some(slot) = self.list::<LEVEL>().get_mut(crate::map::index(listed)) {
                *slot = position;
                listed += 1;
            }
        }
        assert!(listed <= object.members.count, "each member once at most");
        listed
    }

    /// Lists a frozen object's candidate members (the living, and the bodies when it names a
    /// dying or decaying action or they are trees, class `+0x619`, [`candidate`]) into its
    /// list. The membership itself keeps every id: `EESMObject::Resolve` (005b5cae) erases only
    /// from a listing it has just made (`local_5`), and passes over a frozen object's dead. So a
    /// unit given to another player by one effect, dead until the tick's end puts its new id in
    /// the list ([`Triggers::replace_units`]), is still a member after another effect of the
    /// same tick named the object.
    pub(super) fn living_members<const LEVEL: u8>(&mut self, index: u32, world: &World<'_>) -> u32 {
        let object = self.storage.objects[crate::map::index(index)];
        let span = object.members;
        let mut listed = 0u32;
        for at in span.range() {
            let id = self.storage.members[at];
            let Some(position) = world.index_of(id) else { continue };
            let unit = &world.units()[crate::map::index(position)];
            if !candidate(&object, unit, world.class_of(unit)) {
                continue;
            }
            if let Some(slot) = self.list::<LEVEL>().get_mut(crate::map::index(listed)) {
                *slot = position;
                listed += 1;
            }
        }
        assert!(object.frozen, "a frozen object's");
        assert!(listed <= span.count, "each member once at most");
        listed
    }

    /// Keeps the units a dynamic object just listed, as many as its room holds, for the AI
    /// effects that aim by them (`EESMObject +0x1c`, cleared as the next listing starts).
    fn keep_listing<const LEVEL: u8>(&mut self, index: u32, listed: u32, world: &World<'_>) {
        let object = self.storage.objects[crate::map::index(index)];
        assert!(object.dynamic && !object.frozen, "a dynamic object's");
        let count = listed.min(object.listing_room);
        for at in 0..count {
            let position = self.list::<LEVEL>()[crate::map::index(at)];
            self.storage.members[crate::map::index(object.members.first + at)] =
                world.units()[crate::map::index(position)].id;
        }
        self.storage.objects[crate::map::index(index)].members.count = count;
        assert!(object.members.first + count <= self.members_used, "in its room");
    }

    /// Freezes an object on the units just listed. The game stops when member storage is full.
    pub(super) fn freeze<const LEVEL: u8>(&mut self, index: u32, listed: u32, world: &World<'_>) {
        let first = self.members_used;
        let end = first.checked_add(listed).expect("a bounded storage");
        let most = self.storage.members.len();
        assert!(
            crate::map::index(end) <= most,
            "the triggers' members are full: {first} held, {listed} more, {most} fit"
        );
        for at in 0..listed {
            let position = self.list::<LEVEL>()[crate::map::index(at)];
            self.storage.members[crate::map::index(first + at)] =
                world.units()[crate::map::index(position)].id;
        }
        self.members_used = end;
        let object = &mut self.storage.objects[crate::map::index(index)];
        object.frozen = true;
        object.members = Span { first, count: listed };
        assert!(object.members.count > 0);
        assert!(crate::map::index(self.members_used) <= self.storage.members.len());
    }

    /// Whether the port simulates every test `object` makes on a unit, its proximity test
    /// included: the object that test names must be simulated, and test no proximity itself
    /// wherever its tests apply.
    pub(super) fn tests_simulated(&self, object: &Object) -> bool {
        let simulated = self.tests_simulated_in::<0>(object);
        assert!(!simulated || object.tests_supported(), "its own tests");
        assert!(!simulated || object.area_test <= 2, "areas are in or out");
        simulated
    }

    /// As [`Self::tests_simulated`], for an object resolved at `LEVEL` of a proximity chain:
    /// one at [`PROXIMITY_DEPTH`] may not test proximity in turn.
    pub(super) fn tests_simulated_in<const LEVEL: u8>(&self, object: &Object) -> bool {
        let deeper = |at: u32| match LEVEL {
            0 => self.object_simulated_in::<1>(at),
            1 => self.object_simulated_in::<2>(at),
            _ => false,
        };
        let simulated = object.tests_supported()
            && (object.proximity_test == 0 || deeper(object.proximity_object));
        assert!(!simulated || object.tests_supported());
        assert!(
            !(simulated && LEVEL >= PROXIMITY_DEPTH) || object.proximity_test == 0,
            "the chain's depth"
        );
        simulated
    }
}

/// Whether `member` (of a proximity test's other object) is near the tested `unit`, each
/// given with its position (`FUN_005b599a`). Distances are between the tile of each one's
/// footprint nearest the other's anchor tile, squared, in whole tiles. Mode 0: within the
/// member's line of sight; mode 1: the member's weapon reaches the unit
/// (`UnitInWeaponRange_005f0ce8`, with its aim point, arc and line of fire; it may leave the
/// member on another weapon mount), or without the models the stand-in between centers; mode 2:
/// at most 2 (`DAT_00825784`), so touching, diagonals included; any other mode is never near.
fn close(world: &mut World<'_>, member: (u32, &Unit), unit: (u32, &Unit), mode: u32) -> bool {
    let ((member_at, member), (unit_at, unit)) = (member, unit);
    assert!(!member.held && !unit.held, "both stand on the map");
    let (sight, range) = (world.class_of(member).line_of_sight, world.class_of(member).range);
    let (member_anchor, member_size) = anchor(world, member);
    let (unit_anchor, unit_size) = anchor(world, unit);
    let from = nearest_footprint_tile(member_anchor, member_size, unit_anchor);
    let to = nearest_footprint_tile(unit_anchor, unit_size, member_anchor);
    let (dx, dy) = (i64::from(from.0 - to.0), i64::from(from.1 - to.1));
    #[allow(clippy::cast_precision_loss, reason = "a distance across one map")]
    let squared = (dx * dx + dy * dy) as f32;
    let near = match mode {
        0 => squared <= sight * sight,
        // Only a complex unit has the weapon (`+0x30`).
        1 if !crate::units::is_complex(world.class_of(member), member.class) => false,
        1 => world.unit_in_weapon_range(member_at, unit_at).unwrap_or_else(|| {
            range != 0.0 && unit.hit_points > 0 && world.within(member_at, unit_at, range)
        }),
        2 => squared <= NEAR_SQUARED,
        _ => false,
    };
    assert!(squared >= 0.0, "a squared distance");
    assert!(mode <= 2 || !near, "an unknown mode is never near");
    near
}

/// How deep a chain of proximity tests the port follows: an object near an object near an
/// object, as the campaigns' deepest (the tutorial's two triggers in The Basics) are.
pub(super) const PROXIMITY_DEPTH: u8 = 2;

/// Mode 2's squared distance in tiles (`DAT_00825784`).
const NEAR_SQUARED: f32 = 2.0;

/// A unit's anchor tile, the low corner of its square footprint, and the footprint's side
/// (`class+0x58c`, at most 16 here).
pub(super) fn anchor(world: &World<'_>, unit: &Unit) -> ((i32, i32), i32) {
    let size = world.class_of(unit).tile_size.clamp(1, 16);
    let tile = if size < 2 { unit.tile() } else { unit.corner(size) };
    assert!(tile.0 < 512 && tile.1 < 512, "a tile on the map");
    let signed = |v: u32| i32::try_from(v).expect("a tile on the map");
    assert!((1..=16).contains(&size));
    ((signed(tile.0), signed(tile.1)), signed(size))
}

/// The tile of a footprint (low corner `anchor`, side `size`) nearest `from`
/// (`NearestFootprintTile_0061680d`): the anchor, unless a tile on the footprint's edge, taken
/// column by column, is strictly nearer.
fn nearest_footprint_tile(anchor: (i32, i32), size: i32, from: (i32, i32)) -> (i32, i32) {
    assert!((1..=16).contains(&size), "a footprint's side");
    let distance = |(x, y): (i32, i32)| (from.0 - x).pow(2) + (from.1 - y).pow(2);
    let mut best = (anchor, distance(anchor));
    for x in anchor.0..anchor.0 + size {
        let edge_column = x == anchor.0 || x == anchor.0 + size - 1;
        for y in anchor.1..anchor.1 + size {
            if !edge_column && y != anchor.1 && y != anchor.1 + size - 1 {
                continue;
            }
            let at = distance((x, y));
            if at < best.1 {
                best = ((x, y), at);
            }
        }
    }
    assert!(best.1 <= distance(anchor), "never farther than the anchor");
    assert!((anchor.0..anchor.0 + size).contains(&best.0.0), "on the footprint");
    best.0
}

/// The unit attributes object tests read (`FUN_005b6fa0`): 0 hit points, 8 the units aboard,
/// 9 the garrison count, 10 the rounds, 12 the attack timer, 16 whether its construction is finished, 17 to 19 its marks, 49 its
/// attack, 51 its flight time, 52 its hero morale and 53 its occupant room (`super::stats`), 60 its top speed and
/// 66 its footprint's side.
const READ_ATTRIBUTES: [u32; 15] = [
    0,
    super::stats::OCCUPANTS,
    9,
    crate::attributes::AMMUNITION,
    RELOAD,
    16,
    17,
    18,
    19,
    super::stats::ATTACK,
    super::stats::FLIGHT_TIME,
    super::stats::MORALE,
    super::stats::ROOM,
    SPEED,
    FOOTPRINT,
];

/// Whether object tests read unit attribute `attribute`: [`READ_ATTRIBUTES`], the bonuses
/// (`super::stats::BONUSES`), the flight time left, the class's floats, the carried word and
/// the rot timer.
fn unit_attribute_read(attribute: u32) -> bool {
    let read = READ_ATTRIBUTES.contains(&attribute)
        || super::stats::BONUSES.contains(&attribute)
        || super::stats::CLASS_FLOATS.contains(&attribute)
        || attribute == super::stats::FLIGHT_LEFT
        || attribute == super::stats::CARRIED
        || super::stats::CARRIED_KINDS.contains(&attribute)
        || attribute == super::stats::SCALE
        || super::stats::ROT.contains(&attribute)
        || super::class_stats::READ.contains(&attribute)
        || super::x87_stats::READ.contains(&attribute);
    assert!(!read || attribute <= 74, "every read attribute is a case of the switch");
    read
}

/// Attribute 12: the attack timer in milliseconds (`u+0x2a0`), as a percentage of the owner's
/// reload (stats `+0x138`; `FUN_005b6fa0` case 0xc, `crate::ammunition`).
const RELOAD: u32 = 12;
/// Attribute 60: the player's top speed for the class (stats `+0xac`) times
/// [`SPEED_FACTOR`], truncated (`FUN_005b6fa0` at 005b78cf).
const SPEED: u32 = 60;
/// Attribute 66: the side of the class's square footprint (`class+0x58c`, at 005b7974).
const FOOTPRINT: u32 = 66;
/// `DAT_00826808`: milliseconds to seconds, a little more than a thousandth as an `f32`.
const MILLISECONDS_TO_SECONDS: f32 = 0.001;
/// `DAT_00825994`: what attribute 60 scales speeds by.
const SPEED_FACTOR: f32 = 20.0;
/// `DAT_00827ac0`: the base speed attribute 60's percentage needs to exceed.
const SPEED_EPSILON: f32 = 1.0e-4;
/// Actions 6001 to 6004, dying and decaying: an object naming one lists the dead too.
const DYING_ACTIONS: core::ops::RangeInclusive<u32> = 6001..=6004;

/// Whether `unit` may reach `object`'s tests (`EESMObject::Resolve` 005b5cae): a living unit,
/// or a dead one still in its player's list (a body, or one Dead queued for delete this tick)
/// when the object names a dying or decaying action (6001 to 6004) or the unit is a tree
/// (class `+0x619`, `Class::is_tree`, asked at 005b5f80), so a felled tree stays a candidate
/// until it is deleted and a destroyed building does not.
fn candidate(object: &Object, unit: &Unit, class: &crate::classes::Class) -> bool {
    let admits = DYING_ACTIONS.contains(&object.action) || class.is_tree;
    // A gate standing with no hit points (`Unit::spent`) is no living one: `+0x3c` is asked.
    let lives = unit.alive && !unit.spent();
    let candidate = lives || (admits && !unit.deleted);
    assert!(!candidate || !unit.deleted, "a deleted unit is in no list");
    assert!(candidate || !lives, "the living always are");
    candidate
}

/// A unit's current action as the action test reads it: its script's action, or for a unit no
/// script drives, Idle while it has no order and none (0) while it has one.
fn current_action(unit: &Unit) -> u32 {
    let action = if unit.action != 0 {
        unit.action
    } else if unit.order == crate::units::Order::Idle {
        crate::behavior::action::IDLE
    } else {
        0
    };
    assert!(unit.action == 0 || action == unit.action, "a script's action is its own");
    assert!(action == 0 || action >= 1000, "action ids start at 1000");
    u32::from(action)
}

/// Whether `player` sees `unit` (`IsUnitVisibleToPlayer_00631b64` with its third argument 0,
/// which reads the tile counters and not whole-map sight): [`visible_to`] without it.
fn visible(world: &World<'_>, unit: &Unit, player: u8) -> bool {
    visible_to(world, unit, player, false)
}

/// Whether `player` sees `unit` (`IsUnitVisibleToPlayer_00631b64`): an enemy's cloaked unit
/// while hidden is seen by nobody at war with its owner (`+0x339`, `+0x33a`); otherwise a unit
/// whose footprint is wider than a tile, or a gate (unit class 25), when any tile
/// `ListFootprintTiles_00635629` lists is seen (counter 2 or more): a gate's every part, an
/// Airport's runway too. Any other unit is seen when its own tile is. With `whole_map`
/// (the third argument 1) a tile also counts as seen when the player sees the whole map
/// (`TileIsVisibleToPlayer_0044e46e`, `+0x465`). A unit off the map is seen by nobody. The
/// original answers true before any of that when the player's sight is off (`+0x466`,
/// [`World::sight_on`]); the port has no world without one.
pub(crate) fn visible_to(world: &World<'_>, unit: &Unit, player: u8, whole_map: bool) -> bool {
    assert!(usize::from(player) < crate::world::PLAYER_COUNT_MAX, "a player slot");
    if !world.sight_on(player) {
        return true;
    }
    if unit.held || world.hidden_from(unit, player) {
        return false;
    }
    let everything = whole_map && world.sees_all(player);
    let side = world.map().side();
    let seen = |(x, y): (u32, u32)| {
        let on_map = x < side && y < side;
        on_map && (everything || world.map().visibility(u32::from(player), x, y) >= 2)
    };
    let kind = world.class_of(unit);
    let visible = if kind.tile_size > 1 || kind.unit_class == GATE {
        world.any_footprint_tile(unit, seen)
    } else {
        seen(unit.tile())
    };
    assert!(!unit.held, "units off the map are seen by nobody");
    assert!(usize::from(player) < crate::world::PLAYER_COUNT_MAX, "a player slot");
    visible
}

/// The unit class of gates (`class+0x4b4`).
const GATE: i32 = 25;

impl World<'_> {
    /// Whether `player` sees `unit` as the sounds ask (`IsUnitVisibleToLocalPlayer_0051f96f`:
    /// `IsUnitVisibleToPlayer_00631b64` with its third argument 1, whole-map sight counting):
    /// [`visible_to`] for the view.
    pub fn unit_visible_to(&self, unit: &Unit, player: u8) -> bool {
        assert!(usize::from(player) < crate::world::PLAYER_COUNT_MAX, "a player slot");
        assert!(self.unit(unit.id).is_some_and(|u| u.id == unit.id), "a unit of the world");
        visible_to(self, unit, player, true)
    }
}

/// A unit's attribute as an object test reads it (`FUN_005b6fa0`), signed as it is compared.
/// Hit points and the garrison count can be read as a percentage of the player's maximum hit
/// points or the class's capacity: 100 when that maximum is not positive or the value reaches it
/// exactly, 0 for nothing, else `value × 100 / maximum` truncated (`_ftol` 0053ba92).
fn unit_attribute(world: &World<'_>, unit: &Unit, attribute: u32, percent: bool) -> i32 {
    assert!(unit_attribute_read(attribute), "a read attribute");
    let signed = |word: u32| i32::from_ne_bytes(word.to_ne_bytes());
    let kind = world.kind(unit.owner, unit.class);
    let (value, maximum) = match attribute {
        0 => (signed(unit.hit_points), signed(kind.hit_points)),
        9 => (signed(unit.garrison), signed(kind.garrison_capacity)),
        // The rounds against the class's (case 0xa) and the attack timer against the owner's
        // reload (case 0xc), both of a complex unit only.
        crate::attributes::AMMUNITION | RELOAD
            if !crate::units::is_complex(world.class_of(unit), unit.class) =>
        {
            return 0;
        }
        crate::attributes::AMMUNITION => (
            signed(unit.ammunition),
            signed(world.rules.classes[usize::from(unit.class)].ammunition),
        ),
        RELOAD => (unit.reload_milliseconds, signed(kind.reload_milliseconds)),
        16 => return i32::from(!unit.foundation),
        SPEED => return speed(world, unit, percent),
        super::stats::ATTACK | super::stats::FLIGHT_TIME | super::stats::MORALE => {
            return super::stats::read(world, unit, attribute, percent);
        }
        super::stats::OCCUPANTS | super::stats::ROOM => {
            return super::stats::read_room(world, unit, attribute, percent);
        }
        other
            if other == super::stats::FLIGHT_LEFT
                || super::stats::CLASS_FLOATS.contains(&other) =>
        {
            return super::stats::read_other(world, unit, attribute, percent);
        }
        carried
            if carried == super::stats::CARRIED
                || super::stats::CARRIED_KINDS.contains(&carried) =>
        {
            return super::stats::read_carried(world, unit, attribute, percent);
        }
        super::stats::SCALE => return super::stats::read_scale(world, unit, percent),
        rot if super::stats::ROT.contains(&rot) => {
            return super::stats::read_rot(world, unit, attribute, percent);
        }
        bonus if super::stats::BONUSES.contains(&bonus) => {
            return super::stats::read_bonus(world, unit, attribute, percent);
        }
        more if super::class_stats::READ.contains(&more) => {
            return super::class_stats::read(world, unit, attribute, percent);
        }
        more if super::x87_stats::READ.contains(&more) => {
            return super::x87_stats::read(world, unit, attribute, percent);
        }
        FOOTPRINT if percent => return 100,
        FOOTPRINT => return signed(world.rules.classes[usize::from(unit.class)].tile_size),
        mark => return signed(unit.marks[crate::map::index(mark - crate::attributes::FIRST_MARK)]),
    };
    if !percent {
        return value;
    }
    let share = if maximum <= 0 || value == maximum {
        100
    } else if value == 0 {
        0
    } else {
        super::stats::percentage(value, maximum)
    };
    assert!(maximum > 0 || share == 100, "no maximum reads as whole");
    assert!(value != 0 || maximum <= 0 || share == 0, "nothing reads as none");
    share
}

/// Attribute 60 (`FUN_005b6fa0` at 005b78cf): the player's top speed for the unit's class times
/// 20, truncated; as a percentage, that value × 100 over the class's base speed times 20,
/// truncated, or 100 when the base speed is not above 0.0001.
fn speed(world: &World<'_>, unit: &Unit, percent: bool) -> i32 {
    let top = world.kind(unit.owner, unit.class).maximum_velocity;
    let value = super::stats::ftol(crate::scalar::X87::load(top) * SPEED_FACTOR);
    let base = world.rules.classes[usize::from(unit.class)].maximum_velocity;
    if !percent {
        return value;
    }
    // `fild value; fmul 100; fld base; fmul 20; fdivp` (005b790a), then `_ftol`.
    let share = if base > SPEED_EPSILON {
        let scaled =
            super::stats::fild(value) * 100.0f32 / (crate::scalar::X87::load(base) * SPEED_FACTOR);
        super::stats::ftol(scaled)
    } else {
        100
    };
    assert!(base > SPEED_EPSILON || share == 100, "no base speed reads as whole");
    assert!(value != 0 || share == 0 || share == 100, "no speed reads as none");
    share
}

/// Player attribute 10: a computer player's difficulty.
const DIFFICULTY: u32 = 10;

/// A player attribute (`FUN_005aacc4`): 0 a random stockpile (a draw), 1 the five stockpiles
/// summed, 2 to 6 one stockpile, 7 the population the added units take, 8 the population cap,
/// 9 the units in the player's list (`+0x460`, dead ones not yet deleted included), 10 the
/// difficulty its computer player plays at (`+0x9b4`'s `+0xba4`: the game's `difficulty`
/// unless Set AI Variable changed it), 0 for a person, 11 to 20 the scenario variables, 21 to
/// 30 the tribute records, 31 and up the latest value of statistic `attribute − 30`
/// (`GetLastValue`). Unsigned, as the original compares it.
pub(super) fn attribute(
    world: &mut World<'_>,
    (player, difficulty): (u8, u32),
    attribute: u32,
) -> u32 {
    let attribute = if attribute == 0 { world.random_integer(2, 6) } else { attribute };
    let stockpile = world.player(player).expect("specs name players in the game").stockpile;
    let as_unsigned = |amount: i32| u32::from_ne_bytes(amount.to_ne_bytes());
    let value = match attribute {
        1 => ATTRIBUTE_SLOTS[2..]
            .iter()
            .fold(0u32, |sum, slot| sum.wrapping_add(as_unsigned(stockpile[*slot]))),
        2..=6 => as_unsigned(stockpile[ATTRIBUTE_SLOTS[crate::map::index(attribute)]]),
        // `CountPopulation(0, 0)` (00556e11): the population the added units take, `+0xb10`.
        7 => as_unsigned(world.count_population(player, false, false)),
        8 => population_cap(world, player),
        9 => world.player_unit_count(player),
        DIFFICULTY if world.is_computer(player) => {
            let base = i32::try_from(difficulty).unwrap_or(i32::MAX);
            as_unsigned(world.ai_variables.difficulty(player, base))
        }
        DIFFICULTY => 0,
        variable if VARIABLES.contains(&variable) => {
            as_unsigned(world.variable(player, variable - VARIABLES.start()))
        }
        tribute if crate::player_records::TRIBUTE_IDS.contains(&tribute) => {
            as_unsigned(world.tribute(player, tribute).expect("a player in the game"))
        }
        statistic if statistic >= crate::statistics::FIRST_ATTRIBUTE => {
            let id = u8::try_from(statistic - 30).expect("checked by read_attribute");
            world.player(player).expect("in the game").statistics.last(id)
        }
        _ => 0,
    };
    assert!(
        read_attribute(attribute) && attribute != 0,
        "unsupported attributes are rejected earlier"
    );
    assert!(attribute != DIFFICULTY || world.is_computer(player) || value == 0, "a person's 0");
    value
}

/// Player attribute 8: the population cap, asked through the player's vtable (slot 31,
/// `+0x7c`, at 005aad53), so a computer player answers its population target
/// (`World::population_cap`). With no game limit the cap is the bonuses alone
/// (`EEPlayer::GetPopulationCap` 00556ebc: `DAT_009183d4` is 0), `+0xb20 + +0xb1c` wrapping.
fn population_cap(world: &World<'_>, player: u8) -> u32 {
    let bonus = world.population_tech_bonus[usize::from(player)]
        .wrapping_add(world.population_bonus[usize::from(player)]);
    let cap = world.population_cap(player).unwrap_or(u32::from_ne_bytes(bonus.to_ne_bytes()));
    assert!(usize::from(player) < crate::world::PLAYER_COUNT_MAX, "a player slot");
    assert!(world.population_cap(player).is_some() || cap.to_ne_bytes() == bonus.to_ne_bytes());
    cap
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::tests::Fixture;

    /// A player whose sight is off (`+0x466`) sees every unit, whatever the tile counters say
    /// (`IsUnitVisibleToPlayer_00631b64` answers true first); with it on the unit's own tile
    /// decides, and an unexplored tile hides it.
    #[test]
    fn a_player_with_sight_off_sees_everything() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(1);
        let id = world.spawn(0, 1, 3.5, 3.5, None).unwrap();
        let unit = *world.unit(id).unwrap();
        let (x, y) = unit.tile();
        assert!(world.sight_on(1), "a new game's players see");
        let counter = world.map().visibility(1, x, y);
        assert!(counter < 2, "player 1 has not seen the world's unit: {counter}");
        assert!(!visible_to(&world, &unit, 1, false), "not seen with sight on");
        world.set_sight(1, false);
        assert!(visible_to(&world, &unit, 1, false), "sight off sees all");
        world.set_sight(1, true);
        assert!(!visible_to(&world, &unit, 1, false), "and back");
    }

    /// Which player attributes the port reads: the stockpiles and population, 8 (the cap), 9
    /// (the units in the player's list), the variables, and the statistics it keeps (37 is
    /// food gathered, row 7, 43 to 45 the units by kind, 49 techs researched, 54 tiles
    /// explored, 50 and 51 the clicks and selections reported, 52 the techs made available), and
    /// the tribute records 21 to 30; not 10. Attribute 9 counts a dead
    /// unit until it is deleted, and 37 reads the latest food gathered.
    #[test]
    fn attributes_read_the_list_and_the_statistics() {
        let read: [u32; 13] = [1, 7, 8, 9, 11, 37, 43, 44, 45, 47, 49, 52, 54];
        assert!(read.iter().all(|a| read_attribute(*a)), "{read:?}");
        assert!([61].iter().all(|a| !read_attribute(*a)));
        assert!(read_attribute(10), "a computer player's difficulty");
        assert!(read_attribute(50) && read_attribute(51), "the reported clicks and selections");
        assert!(read_attribute(21) && read_attribute(30), "the tribute records");
        let mut fixture = Fixture::new();
        let mut world = fixture.world(1);
        let unit = world.spawn(1, 1, 3.5, 3.5, None).unwrap();
        world.credit_delivery(1, 2, 30);
        assert_eq!((attribute(&mut world, (1, 1), 9), attribute(&mut world, (1, 1), 37)), (1, 30));
        let index = world.index_of(unit).unwrap();
        world.unit_mut(index).hit_points = 0;
        world.kill(index);
        world.delete_queued();
        assert_eq!(attribute(&mut world, (1, 1), 9), 1, "a body is still in the list");
        world.dead_at_once(index);
        world.delete_queued();
        assert_eq!(attribute(&mut world, (1, 1), 9), 0, "gone once deleted");
        assert!(!world.is_computer(1));
        assert_eq!(attribute(&mut world, (1, 2), 10), 0, "a person has no difficulty");
    }

    /// A dead unit still in its player's list stays a candidate when it is a tree (class
    /// `+0x619`, `Class::is_tree`), as `EESMObject::Resolve` (005b5cae) skips only a unit below
    /// one hit point whose class lacks the byte; any other only an object naming a dying action
    /// takes, and a deleted unit is nobody's candidate.
    #[test]
    fn a_dead_tree_stays_a_candidate() {
        let mut fixture = Fixture::new();
        fixture.classes[1].is_tree = true;
        let mut world = fixture.world(1);
        let flagged = world.spawn(1, 1, 3.5, 3.5, None).unwrap();
        let plain = world.spawn(1, 2, 5.5, 3.5, None).unwrap();
        for id in [flagged, plain] {
            let index = world.index_of(id).unwrap();
            world.unit_mut(index).hit_points = 0;
            world.kill(index);
        }
        world.delete_queued();
        let unit = |id| *world.unit(id).unwrap();
        let (body, other) = (unit(flagged), unit(plain));
        assert!(!body.alive && !body.deleted && !other.alive, "two bodies");
        let object = Object::default();
        assert!(candidate(&object, &body, world.class_of(&body)), "a tree stays");
        assert!(!candidate(&object, &other, world.class_of(&other)), "the other does not");
        let dying = Object { action: 6002, ..Object::default() };
        assert!(candidate(&dying, &other, world.class_of(&other)), "unless the action is dying");
    }

    /// Player attribute 8 is the population cap (`EEPlayer` slot 31, 00556ebc): the player's
    /// share of the game's limit plus its bonus, or the bonus alone with no limit.
    #[test]
    fn attribute_eight_is_the_population_cap() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(1);
        world.population_bonus[1] = 7;
        assert_eq!(attribute(&mut world, (1, 1), 8), 7, "no limit: the bonus");
        world.set_population_limit(200);
        let share = world.base_population_cap(1).unwrap();
        assert_eq!(attribute(&mut world, (1, 1), 8), share, "the share and the bonus");
        assert!(share > 7, "the limit's share counts");
    }
}
