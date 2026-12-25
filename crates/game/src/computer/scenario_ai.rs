//! The groups scenario effects make for the computer players: Create AI Military Group (AI
//! kind 1, `TriggerEffectCreateAIMilitaryGroup_005ab8be`) and Build Object (AI kind 2,
//! `TriggerEffectBuildObject_005ab55d`), `notes/computer_players.md` 6.3.
//!
//! The original runs each inside the trigger pass: for each computer player of the effect's
//! spec it builds a task (`EECPAGTask`: where, at whom, of what kind) and a strategy
//! (`EECPCombatStrategy`: a mission kind, a size and the criteria, beside the units named), and
//! when the strategy holds (`FUN_0047067a`) has its combat manager make a group of it
//! (`CreateGroupFromStrategy` 0045106c, `computer::attack_group`). `triggers::ai` reads the
//! effect into an [`Order`], and [`World::form_scenario_groups`] makes its group there and then,
//! with the kit the computer players lend the world (`computer::kill_answer`), so every draw
//! falls where the original makes it. Only with no kit lent does an order wait for the computer
//! players' step in the same tick **[port]**: before their first step.
//!
//! The units named that fight take the group's first slots; the criterion's class is asked for,
//! the order's size times, of the personnel and then of the unit manager, as any attack group's
//! is; a building it names is filed with the build manager for the order's tile.

use super::Computers;
use super::attack_group::Task;
use super::selector::{Criteria, Strategy};
use crate::world::{PLAYER_COUNT_MAX, World};

/// Orders the trigger pass may post before the computer players step: an effect posts one for
/// each computer player of its spec. Past it the game stops.
pub const ORDERS_MAX: usize = 64;
/// Units one order names, and units it wants. Past either the game stops.
pub const UNITS_MAX: usize = 48;
/// The words one order takes: the header, the point, the counts and the criterion's kind, its
/// value, the size, the target, the units, and the rectangle area.
pub const ORDER_WORDS: usize = 7 + UNITS_MAX;
const _: () = assert!(UNITS_MAX <= 255, "a count in a byte");

/// What an order's strategy asks for (its first criterion, always of kind 3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wanted {
    /// No criterion: only the units named, and the favorites when they are on.
    Empty,
    Class(u16),
    /// A unit kind (`+0x20`).
    Kind(u8),
    /// A criterion whose name the selector passes over.
    Nobody,
}

/// A group a scenario effect asked a computer player to make.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Order {
    pub player: u8,
    /// The strategy's mission kind (`+0x3c`): 4 against an enemy, 5 not, 1 Build Object's.
    pub mission: u8,
    /// Whether the favorites fill what is left (`+0x40`).
    pub favorites: bool,
    /// The task's player (`+0x20`): the target's owner, or a hostile player drawn; 0 the
    /// world's.
    pub enemy: u8,
    pub point: (u16, u16),
    /// The rectangle area the point was drawn in (`crate::rectangle_areas`), 0 none.
    pub rectangle: u16,
    /// The task's kind (`+0x28`: 1, 2 or 7) and mode (`+0x2c`).
    pub kind: u8,
    pub mode: u8,
    /// The task's target unit (`+0x1c`, a pointer there, so the world's first unit, whose id is
    /// 0, is one like any other).
    pub target: Option<u32>,
    pub wanted: Wanted,
    /// The strategy's size (`+0x28`), 0 for one drawn.
    pub size: u32,
    pub units: [u32; UNITS_MAX],
    pub unit_count: u8,
}

impl Order {
    pub const EMPTY: Order = Order {
        player: 0,
        mission: 1,
        favorites: false,
        enemy: 0,
        point: (0, 0),
        rectangle: 0,
        kind: 1,
        mode: 0,
        target: None,
        wanted: Wanted::Empty,
        size: 0,
        units: [0; UNITS_MAX],
        unit_count: 0,
    };

    /// Names `id` among its units, unless it is there. The game stops when there is no room.
    pub fn add_unit(&mut self, id: u32) -> bool {
        let at = usize::from(self.unit_count);
        if self.units[..at].contains(&id) {
            return false;
        }
        crate::room::place("units of a scenario's order", at, UNITS_MAX);
        self.units[at] = id;
        self.unit_count += 1;
        assert!(usize::from(self.unit_count) <= UNITS_MAX, "bounded");
        true
    }

    /// Whether it names or wants anybody (`FUN_0047067a`'s first test).
    pub fn asks(&self) -> bool {
        let asks = self.unit_count > 0 || self.wanted != Wanted::Empty;
        assert!(usize::from(self.unit_count) <= UNITS_MAX, "bounded");
        asks
    }

    /// Its words, in the order the save and the checksum take them.
    fn words(&self) -> [u32; ORDER_WORDS] {
        let mut words = [0u32; ORDER_WORDS];
        let (tag, value) = match self.wanted {
            Wanted::Empty => (0u32, 0u32),
            Wanted::Class(class) => (1, u32::from(class)),
            Wanted::Kind(kind) => (2, u32::from(kind)),
            Wanted::Nobody => (3, 0),
        };
        words[0] = u32::from(self.player)
            | u32::from(self.mission) << 8
            | u32::from(self.enemy) << 16
            | u32::from(self.favorites) << 24;
        words[1] = u32::from(self.point.0) << 16 | u32::from(self.point.1);
        words[2] = u32::from(self.unit_count)
            | u32::from(self.kind) << 8
            | u32::from(self.mode) << 16
            | tag << 24;
        // 0 is no target and `u32::MAX`, which no unit has, the unit of id 0.
        let target = self.target.map_or(0, |id| if id == 0 { u32::MAX } else { id });
        (words[3], words[4], words[5]) = (value, self.size, target);
        words[6..6 + UNITS_MAX].copy_from_slice(&self.units);
        words[6 + UNITS_MAX] = u32::from(self.rectangle);
        assert!(usize::from(self.unit_count) <= UNITS_MAX, "bounded units");
        assert!(tag <= 3, "one of the four");
        words
    }

    /// An order from its words; `None` for words no order makes.
    fn from_words(words: &[u32; ORDER_WORDS]) -> Option<Order> {
        let [player, mission, enemy, favorites] = words[0].to_le_bytes();
        let [unit_count, kind, mode, tag] = words[2].to_le_bytes();
        let wanted = match tag {
            0 => Wanted::Empty,
            1 => Wanted::Class(u16::try_from(words[3]).ok()?),
            2 => Wanted::Kind(u8::try_from(words[3]).ok()?),
            3 => Wanted::Nobody,
            _ => return None,
        };
        let sound = (1..PLAYER_COUNT_MAX).contains(&usize::from(player))
            && usize::from(enemy) < PLAYER_COUNT_MAX
            && matches!(mission, 1 | 4 | 5)
            && matches!(kind, 1 | 2 | 7)
            && mode <= 2
            && usize::from(unit_count) <= UNITS_MAX;
        if !sound {
            return None;
        }
        let mut order = Order {
            player,
            mission,
            favorites: favorites != 0,
            enemy,
            point: (
                u16::try_from(words[1] >> 16).expect("shifted"),
                u16::try_from(words[1] & 0xffff).expect("masked"),
            ),
            rectangle: u16::try_from(words[6 + UNITS_MAX]).ok()?,
            kind,
            mode,
            target: match words[5] {
                0 => None,
                u32::MAX => Some(0),
                id => Some(id),
            },
            wanted,
            size: words[4],
            unit_count,
            ..Order::EMPTY
        };
        order.units.copy_from_slice(&words[6..6 + UNITS_MAX]);
        if order.words() != *words {
            return None;
        }
        assert!(order.player != 0, "a computer player's");
        assert!(usize::from(order.unit_count) <= UNITS_MAX, "bounded");
        Some(order)
    }
}

/// The orders posted and not yet taken, in the order the trigger pass posted them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Orders {
    orders: [Order; ORDERS_MAX],
    count: u8,
}

impl Default for Orders {
    fn default() -> Orders {
        let orders = Orders::EMPTY;
        assert!(orders.is_empty(), "the empty mailbox");
        orders
    }
}

impl Orders {
    pub const EMPTY: Orders = Orders { orders: [Order::EMPTY; ORDERS_MAX], count: 0 };

    /// What decides later play (`crate::world::fields`): the orders posted.
    pub(crate) fn decides(&self) -> impl core::fmt::Debug + PartialEq + '_ {
        let Orders { orders, count } = self;
        let posted = &orders[..usize::from(*count)];
        assert!(posted.len() <= ORDERS_MAX, "bounded");
        assert!(posted.iter().all(|order| order.player != 0), "computer players'");
        posted
    }

    /// The greatest rectangle area an order names, 0 for none: a save's must be the file's.
    pub(crate) fn rectangle_most(&self) -> u16 {
        let posted = &self.orders[..usize::from(self.count)];
        let most = posted.iter().map(|order| order.rectangle).max().unwrap_or(0);
        assert!(most == 0 || !posted.is_empty(), "an order's");
        assert!(posted.len() <= ORDERS_MAX, "bounded");
        most
    }

    pub fn is_empty(&self) -> bool {
        assert!(usize::from(self.count) <= ORDERS_MAX, "bounded");
        // Asked after every unit's turn: the first order's player, not the whole order, which
        // a comparison reads byte by byte.
        assert!(self.count > 0 || self.orders[0].player == 0, "an empty mailbox is clear");
        self.count == 0
    }

    /// Posts `order`. The game stops when the mailbox is full.
    pub fn post(&mut self, order: Order) {
        assert!(order.player != 0, "the world has no computer player");
        let at = usize::from(self.count);
        crate::room::place("a scenario's orders", at, ORDERS_MAX);
        self.orders[at] = order;
        self.count += 1;
        assert!(usize::from(self.count) <= ORDERS_MAX, "bounded");
    }

    /// Its words for the save and the checksum: the count, then each order.
    pub fn visit(&self, visit: &mut dyn FnMut(u32)) {
        visit(u32::from(self.count));
        for order in &self.orders[..usize::from(self.count)] {
            order.words().into_iter().for_each(&mut *visit);
        }
        assert!(usize::from(self.count) <= ORDERS_MAX, "bounded");
    }

    /// The orders from the words [`Orders::visit`] gives; `None` for words no orders make or
    /// that run out. Those of an `older` save, before version 347, name no rectangle area.
    pub fn read(next: &mut dyn FnMut() -> Option<u32>, older: bool) -> Option<Orders> {
        let count = next()?;
        if crate::map::index(count) > ORDERS_MAX {
            return None;
        }
        let mut orders = Orders::EMPTY;
        for slot in 0..crate::map::index(count) {
            let mut words = [0u32; ORDER_WORDS];
            for word in &mut words[..ORDER_WORDS - usize::from(older)] {
                *word = next()?;
            }
            orders.orders[slot] = Order::from_words(&words)?;
        }
        orders.count = u8::try_from(count).expect("checked");
        assert!(usize::from(orders.count) <= ORDERS_MAX, "bounded");
        Some(orders)
    }
}

/// `PickRandomHostilePlayer` (0047d99a) for the trigger pass: one draw when any player is
/// hostile to `player`, else the world's player (slot 0).
pub(crate) fn random_hostile(world: &mut World<'_>, player: u8) -> u8 {
    let enemy = super::defense::random_hostile(world, player);
    assert!(enemy != player, "another player");
    assert!(usize::from(enemy) < PLAYER_COUNT_MAX, "a slot");
    enemy
}

impl World<'_> {
    /// Makes the groups posted there and then, with the kit the computer players lend
    /// (`computer::kill_answer`). With none, they wait for the computer players' step. Returns
    /// how many formed.
    pub(crate) fn form_scenario_groups(&mut self) -> u32 {
        if self.scenario_orders.is_empty() || self.thinking {
            return 0;
        }
        let Some(kit) = self.answer_kit else { return 0 };
        assert!(self.computer_state.started, "a kit is lent once the players start");
        let formed = kit.computers().take_scenario_orders(self);
        assert!(self.scenario_orders.is_empty(), "taken");
        formed
    }

    /// Re-times the attacks Set AI Variable's case 6 asked for there and then
    /// (`SetNextAttackTime` 0043dd2f, called from inside 005b0581), as the groups are made.
    /// Returns how many.
    pub(crate) fn retime_attacks(&mut self) -> u32 {
        if !self.ai_variables.any() || self.thinking {
            return 0;
        }
        let Some(kit) = self.answer_kit else { return 0 };
        assert!(self.computer_state.started, "a kit is lent once the players start");
        let retimed = kit.computers().take_retimes(self);
        assert!(usize::try_from(retimed).is_ok_and(|r| r < PLAYER_COUNT_MAX), "a player each");
        retimed
    }
}

impl Computers<'_> {
    /// The orders scenario effects posted, in their order, each made into its group
    /// ([`Computers::form_ordered`]). Returns how many groups formed.
    pub(crate) fn take_scenario_orders(&mut self, world: &mut World<'_>) -> u32 {
        self.start(world);
        if world.scenario_orders.is_empty() {
            return 0;
        }
        let orders = core::mem::take(&mut world.scenario_orders);
        let mut formed = 0u32;
        for order in &orders.orders[..usize::from(orders.count)] {
            let Some(computer) = super::demand::held(world, order.player) else { continue };
            self.load_player(world, order.player);
            formed += u32::from(self.form_ordered(computer, world, order));
            super::demand::put_back(world, computer);
        }
        assert!(world.scenario_orders.is_empty(), "emptied");
        assert!(formed <= u32::from(orders.count), "a group an order at most");
        formed
    }

    /// One order's group (`CreateGroupFromStrategy` 0045106c). Returns whether one formed.
    fn form_ordered(
        &self,
        computer: &mut super::Computer,
        world: &mut World<'_>,
        order: &Order,
    ) -> bool {
        assert!(order.asks(), "somebody named or wanted");
        assert!(computer.player == order.player, "its own player's");
        let target = order.target;
        let mut task = Task::active(order.enemy, (order.kind, order.mode), order.point, target);
        // An order on a place names the place's rectangle area (kind 8), or its area (kind 1),
        // with its random point (`ResetTileToArea` 0047c879 in 005ab8be), the attack's and the
        // defence's alike: the group's making reads it when the point is (0, 0), and a defence of
        // the place draws a new point of the area at every 6008 (`RefreshLocationFromObject`
        // 0045a11d).
        if target.is_none() && order.rectangle != 0 {
            let id = order.rectangle;
            assert!(world.rectangle_areas().get(id).is_some(), "a rectangle of the file");
            task.object = super::location_object::LocationObject::Rectangle { id };
        } else if target.is_none() {
            let (x, y) = order.point;
            let id = world.area_at((u32::from(x), u32::from(y)));
            if id != 0 {
                task.object = super::location_object::LocationObject::Area { id };
            }
        }
        let criteria = match order.wanted {
            Wanted::Empty => Criteria::Empty,
            Wanted::Class(class) => Criteria::Class(class),
            Wanted::Kind(kind) => Criteria::Kind(i32::from(kind)),
            Wanted::Nobody => Criteria::Nobody,
        };
        // A file's trigger may name any size: one past every game's population is held to the
        // room a request has, and counted **[port]**.
        let most = u32::try_from(super::groups::SLOTS_MAX).expect("small");
        let size = order.size.min(most);
        let over = crate::map::index(order.size - size);
        world.groups.refuse_slots(order.player, over);
        let strategy = Strategy {
            mission: order.mission,
            favorites: order.favorites,
            size,
            criteria,
            ..Strategy::of_mission(1)
        };
        let units = &order.units[..usize::from(order.unit_count)];
        self.create_group_with(computer, world, task, (strategy, units)).is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Orders round-trip through their words, and words no order makes are refused.
    #[test]
    fn orders_round_trip() {
        let mut orders = Orders::EMPTY;
        let mut order = Order {
            player: 3,
            mission: 5,
            favorites: true,
            enemy: 2,
            point: (9, 12),
            rectangle: 4,
            mode: 2,
            target: Some(77),
            wanted: Wanted::Kind(4),
            size: 6,
            ..Order::EMPTY
        };
        assert!(order.add_unit(41));
        assert!(!order.add_unit(41), "once");
        assert!(order.asks() && !Order::EMPTY.asks(), "somebody");
        orders.post(order);
        let mut words = [0u32; 1 + ORDER_WORDS];
        let mut at = 0usize;
        orders.visit(&mut |w| {
            words[at] = w;
            at += 1;
        });
        assert_eq!(at, words.len(), "every word");
        let mut read = 0usize;
        let mut next = || {
            read += 1;
            words.get(read - 1).copied()
        };
        assert_eq!(Orders::read(&mut next, false), Some(orders), "the same back");
        let mut read = 0usize;
        let mut next = || {
            read += 1;
            words[..ORDER_WORDS].get(read - 1).copied()
        };
        let older = Orders::read(&mut next, true).expect("an older save's words");
        assert_eq!(older.orders[0], Order { rectangle: 0, ..order }, "no rectangle");
        for target in [None, Some(0), Some(77)] {
            let aimed = Order { target, ..order };
            assert_eq!(Order::from_words(&aimed.words()), Some(aimed), "{target:?}");
        }
        words[1] &= !0xff;
        let mut read = 0usize;
        let mut next = || {
            read += 1;
            words.get(read - 1).copied()
        };
        assert_eq!(Orders::read(&mut next, false), None, "the world gives no order");
    }

    /// With the computer players started an order is answered at once. One for a building's
    /// class files it with the build manager once for each place of its size, on the order's
    /// tile (`QueueBuildingAt` 00468189), and makes no group; one for a unit kind makes a group
    /// with a slot for each place, a class of the kind drawn for every one of them; one that
    /// names nobody makes none. A unit named leaves the personnel's pool for the group's first
    /// slot, and with a size of 0 the selector draws one.
    #[test]
    fn an_order_is_answered_at_once() {
        use crate::computer::{ATTRIBUTE_COUNT, Attribute, Difficulty, Roster};
        use crate::world::tests::Fixture;
        let mut fixture = Fixture::sized(32);
        fixture.players = 3;
        (fixture.classes[1].tech_id, fixture.classes[4].tech_id) = (9000, 9000);
        (fixture.classes[1].unit_kind, fixture.classes[1].unit_class) = (2, 5);
        (fixture.classes[4].unit_class, fixture.classes[4].maximum_velocity) = (2, 0.0);
        let mut world = fixture.world(5);
        world.spawn(1, 4, 20.5, 20.5, None).unwrap();
        let soldier = world.spawn(1, 1, 16.5, 16.5, None).unwrap();
        world.personnel[1].insert(1, soldier);
        let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        let roster = Roster { citizen: 2, town_center: 4, ..Roster::default() };
        let computers = Computers::new(&world, 1 << 1, &attributes, roster, Difficulty::Medium);
        computers.start(&mut world);
        let order = Order { player: 1, point: (18, 19), size: 3, ..Order::EMPTY };
        let mut answer = |order: Order| {
            for slot in 0..super::super::groups::GROUPS_MAX {
                world.groups.clear(1, slot);
            }
            let before = world.random_state();
            world.scenario_orders.post(order);
            let formed = world.form_scenario_groups();
            assert!(world.scenario_orders.is_empty(), "nothing waits");
            assert_ne!(world.random_state(), before, "the selector's draws");
            let computer = world.computer_state.players[1].expect("a computer player");
            let spots = computer.requests[..usize::from(computer.request_count)]
                .iter()
                .filter(|r| r.building && (r.class, r.spot) == (4, (18, 19)))
                .count();
            let land = world.groups.sub((1, 0, super::super::intelligence::LAND));
            (formed, (world.groups.members(1, 0), land), spots)
        };
        assert_eq!(answer(Order { wanted: Wanted::Nobody, ..order }).0, 0, "nobody");
        let (formed, _, filed) = answer(Order { wanted: Wanted::Class(4), ..order });
        assert_eq!((formed, filed), (0, 3), "three buildings, no group");
        let mut named = Order { mission: 5, size: 0, ..order };
        assert!(named.add_unit(soldier));
        let (formed, group, _) = answer(named);
        assert_eq!((formed, group.0), (1, 1), "the unit alone");
        assert_eq!(group.1.held_list(), &[soldier]);
        let (formed, group, _) = answer(Order { mission: 5, wanted: Wanted::Kind(2), ..order });
        assert_eq!((formed, group.0), (1, 3), "a slot for each of the size");
        let pool = world.personnel[1].first(1);
        assert_eq!(pool, None, "out of the pool");
    }
}
