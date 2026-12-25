//! Garrisons (`notes/garrisons.md`): not a container of units but an upgrade counter. A
//! citizen ordered into a settlement or granary of its owner's walks there and, within reach,
//! enters: it leaves the map for good, with no body, and its population adds to the building's
//! count. A full count replaces the building with the next in its line (Settlement, Town
//! Center, Capitol; Granary, Improved Granary), which keeps the count.
//!
//! Delivered loads gain the garrison bonus (`notes/economy.md` 2.4). Not ported: triggers that
//! set the count, computer players garrisoning, the walk's rendezvous point (the building's tile), and the panel's button. The
//! original replaces the building with a new unit; the port changes its class in place, as a
//! conversion effect does, so it keeps its id.

use crate::behavior::Target;
use crate::behavior::loads::First;
use crate::scalar::X87;
use crate::units::Order;
use crate::world::World;

/// The alert of a garrison order its building refuses (`EEMLoadGarrison::Execute` 004b8fef),
/// the garrison cursor's too (`GarrisonModeMouse_00658fc2`).
const GARRISON_REFUSED: i32 = 0x7c3a;

/// The reach within which a citizen enters: `max(tile size × 1.2, 2)` tiles
/// (`ComputeLoadRange` 0061416e).
const REACH_SCALE: f32 = 1.2;
const REACH_LEAST: f32 = 2.0;
/// The effect kind of a garrison tech's event that names the next tier: `object` becomes
/// `target_object` (kind 22 in every garrison tech's event: 1307, 1308, 1309).
const EFFECT_GARRISON_UPGRADE: i32 = 22;

/// The classes whose rates and capacities fill the delivery bonus's tiers, whatever the
/// building delivered to (`DAT_0094194c` and its neighbours): Settlement, Town Center, Capitol;
/// and the Granary, then the Improved Granary, for farm food delivered to a granary.
pub(crate) const SETTLEMENT: u16 = 43;
pub(crate) const TOWN_CENTER: u16 = 35;
pub(crate) const CAPITOL: u16 = 41;
const GRANARY: u16 = 52;
const IMPROVED_GRANARY: u16 = 698;
const FARM: u16 = 42;
/// The last tiers that take citizens with no garrison tech (`SetUpAcceptance_00614203`).
const LAST_TIERS: [u16; 2] = [CAPITOL, IMPROVED_GRANARY];
/// A mined load earns the bonus when its resource lies within this squared distance of the
/// building (`FUN_00489d06` takes no square root; `notes/citizens.md` 7: about 4.5 tiles).
const MINING_REACH_SQUARED: f32 = 20.0;

/// The squared reach within which a citizen enters a garrison of class `class`
/// (`ComputeLoadRange` 0061416e, the goal's `+0x64`): its tile size times 1.2, at least 2, squared.
pub(crate) fn load_reach_squared(class: &crate::classes::Class) -> f32 {
    #[allow(clippy::cast_precision_loss, reason = "a small size")]
    let reach = (class.tile_size as f32 * REACH_SCALE).max(REACH_LEAST);
    assert!(reach >= REACH_LEAST, "at least the least reach");
    assert!(reach.is_finite(), "a finite reach");
    reach * reach
}

impl World<'_> {
    /// The class a garrison building of `class` becomes when full, and whether it accepts
    /// citizens now (`SetUpAcceptance_00614203`): with no garrison tech it is the last tier,
    /// which accepts only for the Capitol and the Improved Granary (the class's object
    /// `+0x4b8`, 0x29 and 0x2ba); otherwise its next tier is the target of the tech's kind-22 effect on this class, and it
    /// accepts while that tier's own tech is available to `owner`: its node's slot 1,
    /// `EETechTreeNode::IsAvailable` (005bef72, vtable 0083085c), which [`World::available`] is.
    pub fn garrison_upgrade(&self, owner: u8, class: u16) -> (Option<u16>, bool) {
        let kind = self.kind(owner, class);
        let Some(tech) = crate::techs::find(self.rules.techs, kind.garrison_tech) else {
            return (None, LAST_TIERS.contains(&class));
        };
        let next = self
            .rules
            .catalog
            .event(tech.research_event)
            .into_iter()
            .find(|e| e.kind == EFFECT_GARRISON_UPGRADE && e.object == i32::from(class))
            .and_then(|e| u16::try_from(e.target_object).ok())
            .filter(|c| self.rules.classes.get(usize::from(*c)).is_some_and(|k| k.present));
        let accepting = next.is_some_and(|c| {
            let tech_id = self.rules.classes[usize::from(c)].tech_id;
            crate::techs::find(self.rules.techs, tech_id).is_some_and(|t| self.available(owner, t))
        });
        assert!(next != Some(class), "a tier is not its own next");
        assert!(!accepting || next.is_some(), "a tier with a tech accepts only toward its next");
        (next, accepting)
    }

    /// The load-garrison goal made for `building` as it stands (`SetUpAcceptance_00614203`, from
    /// the constructor's 006143ea): the count its room when it takes citizens, else 0.
    pub(crate) fn garrison_target(&self, building: &crate::units::Unit) -> Target {
        let (upgrade, accepting) = self.garrison_upgrade(building.owner, building.class);
        let capacity = self.kind(building.owner, building.class).garrison_capacity;
        let count = if accepting { capacity } else { 0 };
        assert!(accepting || count == 0, "nobody is waited for");
        assert!(upgrade != Some(building.class), "a tier is not its own next");
        Target::Garrison { count, upgrade, accepting, other: None }
    }

    /// `load` of `load_type` delivered to `building` from `resource` with the garrison bonus
    /// (`FUN_0062f4d3`; `notes/economy.md` 2.4): stone, gold and iron from a resource within
    /// reach of the building, and farm food delivered to a granary, gain a share per citizen
    /// garrisoned there, filled in tiers at the fixed classes' rates; then
    /// `round((1 + bonus) × load)`.
    pub(crate) fn with_garrison_bonus(
        &self,
        (building, resource): (&crate::units::Unit, Option<&crate::units::Unit>),
        (load_type, load): (u8, i32),
    ) -> i32 {
        let near =
            |r: &crate::units::Unit| self.distance_to_unit(building, r) <= MINING_REACH_SQUARED;
        // `DeliverResources` measures the last resource from the building in both branches; a
        // mined load from too far falls through to the farm test, which it cannot pass.
        let granary = matches!(building.class, GRANARY | IMPROVED_GRANARY);
        let bonus = match resource {
            Some(r) if (4..=6).contains(&load_type) && near(r) => {
                self.tiers(building.garrison, [SETTLEMENT, TOWN_CENTER], Some(CAPITOL))
            }
            Some(r) if load_type == 2 && r.class == FARM && granary && near(r) => {
                self.tiers(building.garrison, [GRANARY, IMPROVED_GRANARY], None)
            }
            _ => X87::load(0.0),
        };
        if bonus <= 0.0f32 {
            return load;
        }
        // `fadd` 1.0, `fimul` the load, `fstp` as `f32`, then `fistp` (0062f69c to 0062f6ab).
        let scaled = ((bonus + 1.0f32) * X87::load_double(f64::from(load))).store();
        let scaled = crate::scalar::round_ties_even(scaled);
        assert!(scaled >= load.min(0), "a load");
        assert!(load < 0 || scaled >= load, "the bonus never takes away");
        scaled
    }

    /// The bonus of `count` garrisoned: those up to the first class's capacity at its rate, the
    /// next up to the second's capacity at that one's, and any left at `rest`'s rate, or at none;
    /// summed on the stack from the last tier to the first (0062f54a to 0062f5c9, 0062f62a to
    /// 0062f68f). The second tier's room is compared unsigned, as the original compares it.
    fn tiers(&self, count: u32, [first, second]: [u16; 2], rest: Option<u16>) -> X87 {
        let class = |id: u16| self.rules.classes.get(usize::from(id));
        let capacity = |id: u16| class(id).map_or(0, |c| c.garrison_capacity);
        let gain = |id: u16, held: u32| {
            X87::load(class(id).map_or(0.0, |c| c.garrison_bonus))
                * X87::load_double(f64::from(held))
        };
        let lowest = count.min(capacity(first));
        let next = (count - lowest).min(capacity(second).wrapping_sub(lowest));
        let left = count - lowest - next;
        let mut bonus = gain(second, next);
        if let Some(rest) = rest {
            bonus = gain(rest, left) + bonus;
        }
        let bonus = bonus + gain(first, lowest);
        assert!(lowest + next + left == count, "each garrisoned in one tier");
        assert!(bonus.double().is_finite(), "a share");
        bonus
    }

    /// A command from `player` to garrison its citizen `unit` in its building `container`
    /// (`EEMLoadGarrison::Execute` 004b8fef): the citizen may garrison, the building has room
    /// and is finished; the citizen walks to the building's tile and enters when in reach.
    pub(crate) fn order_garrison(&mut self, player: u8, unit: u32, container: u32) {
        self.order_garrison_after(player, unit, container, First::Push);
    }

    /// [`World::order_garrison`], the goal queue first left, advanced or emptied as `first` says
    /// its sender does.
    pub(crate) fn order_garrison_after(
        &mut self,
        player: u8,
        unit: u32,
        container: u32,
        first: First,
    ) {
        let Some(index) = self.owned(player, unit) else { return };
        let Some(host) = self.owned(player, container) else { return };
        let (citizen, building) =
            (self.units[crate::map::index(index)], self.units[crate::map::index(host)]);
        let capacity = self.kind(player, building.class).garrison_capacity;
        let can = self.kind(player, citizen.class).can_garrison;
        if !can || capacity == 0 || building.foundation || building.held || index == host {
            return;
        }
        assert!(building.owner == player && citizen.owner == player, "both the player's");
        assert!(building.alive && citizen.alive, "both alive");
        // A scripted building takes a load-garrison goal; one that takes no citizens now sends
        // nobody (`crate::behavior::garrisons`), and the sender is alerted at the building
        // (`MinimapFlare_0055eda6` kind 2, 0x7c3a), once for the message.
        if building.action != 0 && !self.garrison_goal(host, first) {
            // Only the message alerts; a trigger's and a computer player's orders do not.
            if first == First::Push {
                let (x, y) = self.anchor(&building);
                let at = (i32::try_from(x).expect("on the map"), i32::try_from(y).expect("on"));
                self.raise_message_alert(player, at, GARRISON_REFUSED);
            }
            return;
        }
        let (x, y) = self.anchor(&building);
        let tile = (u16::try_from(x).expect("on the map"), u16::try_from(y).expect("on the map"));
        // A citizen whose script has the passenger actions takes the goal's clone and runs
        // them (`crate::behavior::loads`), its rendezvous the tile the building keeps, its
        // footprint's low corner (006141b6: `+0x1c`, `+0x20`).
        if building.action != 0 && self.has_passenger_actions(&citizen) {
            let (x, y) = self.kept_tile(&building);
            let kept = (u16::try_from(x).expect("a tile"), u16::try_from(y).expect("a tile"));
            self.board_goal(index, (container, true), kept, first);
            return;
        }
        self.order_move(player, unit, tile);
        self.units[crate::map::index(index)].garrison_into = Some(container);
        assert!(capacity > 0, "a building with room");
        assert_ne!(unit, container, "a citizen is not its own garrison");
    }

    /// In a citizen's own turn in the tick, as the original's loading action runs in the
    /// unit's update: bound for a garrison that is now within reach, it enters it, or is
    /// refused when the building is full or not accepting; a building whose count reaches its
    /// capacity becomes its next tier. A citizen whose building is gone, or that was ordered
    /// elsewhere, gives up.
    pub(crate) fn garrison_turn(&mut self, index: u32) {
        // Most units are going into no building: they leave before the unit is copied.
        if self.units[crate::map::index(index)].garrison_into.is_none() {
            return;
        }
        let unit = self.units[crate::map::index(index)];
        let Some(container) = unit.garrison_into else { return };
        assert!(unit.alive && !unit.held, "a citizen on the map takes its turn");
        // A citizen holding the goal's clone enters by its script (`behavior::loads`).
        if self.boards_live(&unit) {
            return;
        }
        // One whose script has the passenger actions enters by them alone (`TryLoadUnit`
        // 00614484, from LoadIntoContainer): given another order it stays in the building's set
        // and goes about that order.
        if unit.action != 0 && self.has_passenger_actions(&unit) {
            return;
        }
        assert!(index < self.unit_count, "a unit in the table");
        let host = self.index_of(container).filter(|h| {
            let building = &self.units[crate::map::index(*h)];
            let stands = building.alive && building.hit_points > 0;
            stands && !building.held && building.owner == unit.owner
        });
        let walking = matches!(unit.order, Order::Move { .. }) || unit.goal.is_some();
        let Some(host) = host.filter(|_| unit.alive && walking) else {
            self.units[crate::map::index(index)].garrison_into = None;
            return;
        };
        let building = self.units[crate::map::index(host)];
        assert!(building.alive && building.owner == unit.owner, "a living own garrison");
        let reach = load_reach_squared(self.kind(building.owner, building.class));
        let (dx, dy) = (unit.x - building.x, unit.y - building.y);
        if dx * dx + dy * dy <= reach {
            self.enter_garrison(index, host);
        }
    }

    /// Citizen `index` reaches garrison `host` (`TryLoadUnit` 00614484, `FUN_005e8830`): first
    /// it drops off what it carries when the building takes that resource
    /// (`BuildingAcceptsResource` 005e911a, `DeliverResources` 0062f4d3, before the count is
    /// looked at); then with room and the building accepting, its population joins the count
    /// and it leaves the map for good; otherwise it stops outside. A full count upgrades the
    /// building.
    pub(crate) fn enter_garrison(&mut self, index: u32, host: u32) {
        self.deliver_if_taken(index, host);
        let (citizen, building) =
            (self.units[crate::map::index(index)], self.units[crate::map::index(host)]);
        let capacity = self.kind(building.owner, building.class).garrison_capacity;
        let population = self.kind(citizen.owner, citizen.class).population;
        let (next, accepting) = self.garrison_upgrade(building.owner, building.class);
        assert!(capacity > 0, "only a garrison is entered");
        assert!(crate::conversion::holds(capacity, building.garrison), "a count it can hold");
        let entering = &mut self.units[crate::map::index(index)];
        entering.garrison_into = None;
        entering.awaited_by.remove(building.id);
        // The citizen's own clone of the goal refuses it once its count is met (`TryLoadUnit`
        // 00614484), whatever goal the building holds by now and whichever tier is to be had: the
        // count is the order's. One that kept none asks the building's goal, or the building. A
        // scripted building upgrades through its script.
        let own = match citizen.goal.target {
            Target::Board { container, garrison: true, own, .. } if container == building.id => {
                own.count
            }
            _ => None,
        };
        let holds = matches!(building.goal.target, Target::Garrison { .. });
        let scripted = holds || building.action != 0;
        let met = match (own, building.goal.target) {
            (Some(count), _) | (None, Target::Garrison { count, .. }) => count == building.garrison,
            _ => !accepting,
        };
        if met || building.garrison.saturating_add(population) > capacity {
            // Refused, a scripted citizen goes Idle, its entry run (`SetAction(5000)` and the
            // class's slot 29), which advances its goals.
            if citizen.action != 0 {
                self.go_idle(index);
            } else {
                self.stop(index);
            }
            return;
        }
        self.units[crate::map::index(host)].garrison += population;
        assert!(self.units[crate::map::index(host)].garrison >= population, "the entrant counted");
        // The entry sounds at the building (`TryLoadUnit` 00614484: 0x86); a refusal is silent.
        self.note_noise(crate::noises::GARRISONED, (building.x, building.y));
        // `FUN_005e8830` takes it off the map first (`TakeUnitOffMap_005ef8a8`): with a goal
        // Idle's entry runs, with its draws, and gives up the worker place it still held. Then it
        // is dead at once: no body, no death animation.
        self.take_off_map(index, (building.x, building.y));
        // One a change of owner left with no hit points is counted in too, and the kill does
        // nothing to it (005ed46b): it stays off the map for good.
        if !citizen.spent() {
            self.units[crate::map::index(index)].hit_points = 0;
            self.kill_as(index, crate::units::Killed::Gone);
        }
        // `FUN_005e8830` lowers the entrant's kind's row (`FUN_0055dd66`).
        self.uncount_kind(&citizen);
        let count = self.units[crate::map::index(host)].garrison;
        if count >= capacity && !scripted {
            if let Some(next) = next {
                self.upgrade_garrison(host, next);
            }
        }
        assert!(count <= capacity, "the count stays within the room");
        let entered = &self.units[crate::map::index(index)];
        assert!(!entered.alive || (entered.spent() && entered.held), "the citizen is gone");
    }

    /// A full garrison becomes class `next` (`FUN_006147b0`, `FUN_0062f192`), keeping its share
    /// of health and its count. The original leaves an old one at exactly 0 hit points standing
    /// beside the new (005ed46b) **[gap: `notes/missing_logic.md`]**.
    pub(crate) fn upgrade_garrison(&mut self, host: u32, next: u16) {
        let building = self.units[crate::map::index(host)];
        let (old, new) =
            (*self.kind(building.owner, building.class), *self.kind(building.owner, next));
        self.sight(host, false);
        // `ReplaceUnitWithClass_0062f192` makes the next class's unit through the factory.
        let complex = self.rebuild_as_new(host, building.owner, next);
        // Its `CopyFrom` carries the attack timer to the new class's reload.
        self.carry_reload(host, (building.owner, building.class), (building.owner, next));
        self.rebuilt_from(host, &building, next);
        self.passengers_handed(&building, host);
        // It queues the pair for the tick's end (`crate::unit_swaps`), which keeps the new
        // building in the selections and the scenario's objects that held the old.
        self.queue_replaced(&building, host, complex);
        let upgraded = &mut self.units[crate::map::index(host)];
        upgraded.class = next;
        // `ReplaceUnitWithClass_0062f192` sets the share rounded to the nearest, not up.
        let held = building.signed_hit_points();
        let health = crate::chains::replaced_health(held, old.hit_points, new.hit_points);
        upgraded.set_health(i64::from(health));
        upgraded.order = Order::Idle;
        self.rostered(host);
        self.moved(host);
        self.rebuilt_afresh(host, &building);
        self.sight(host, true);
        // `ReplaceUnitForNewOwner_0062f2e5` gains a finished building again, which moves the
        // units off its footprint (`crate::eviction`) and joins its towns, under the new
        // unit's id; then the old one is killed, leaving them (`crate::rebuilt`).
        if !building.foundation {
            self.gain_finished(self.units[crate::map::index(host)].id);
        }
        self.rebuilt_old_leaves_towns(host, building);
        self.rebuilt_old_leaves_records(host, building);
        self.keeper_rebuilt(host, &building);
        self.rebuilt_old_unblocks(host, &building);
        self.rebuilt_old_refunds(host, &building);
        // `ReplaceUnitWithClass_0062f192` builds a new unit of the next class, whose
        // `EEPlayer::AddUnit` (005549d1) researches that class's tech: a finished unit's, at
        // the tick's end while one runs.
        self.research_when_added(host);
        assert_eq!(self.units[crate::map::index(host)].garrison, building.garrison, "kept");
        assert_eq!(self.units[crate::map::index(host)].class, next, "the next tier");
        assert!(self.units[crate::map::index(host)].hit_points >= 1, "still standing");
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use crate::command::{Action, Command};
    use crate::world::tests::Fixture;

    /// A garrison order on a mixed selection (`EEMLoadGarrison::Execute` 004b8fef): the citizen
    /// goes in and the soldier, whose class does not garrison, walks to the building's tile;
    /// nothing is ordered of the soldier before the last member.
    #[test]
    fn those_who_cannot_garrison_walk_to_the_building() {
        use crate::group_move::{FIRST, LAST};
        let mut fixture = Fixture::new();
        fixture.classes.resize(42, fixture.classes[4]);
        fixture.classes[41].garrison_capacity = 2;
        fixture.classes[41].garrison_tech = -1;
        fixture.classes[41].tile_size = 2;
        fixture.classes[2].can_garrison = true;
        fixture.classes[2].population = 1;
        let mut world = fixture.world(5);
        let hall = world.spawn(1, 41, 7.0, 7.0, None).unwrap();
        let soldier = world.spawn(1, 1, 2.5, 3.5, None).unwrap();
        let citizen = world.spawn(1, 2, 3.5, 3.5, None).unwrap();
        let member = |unit, marks| {
            let plain = Action::Garrison { unit, container: hall };
            let action = crate::group_move::member_of(plain, marks).unwrap();
            assert!(matches!(action, Action::Member { order: 0x7b, .. }), "{action:?}");
            Command { tick: 0, player: 1, sequence: unit, action }
        };
        world.apply(member(soldier, FIRST));
        assert_eq!(world.unit(soldier).unwrap().order, crate::units::Order::Idle, "not yet");
        world.apply(member(citizen, LAST));
        assert_eq!(world.unit(citizen).unwrap().garrison_into, Some(hall), "goes in");
        let walker = world.unit(soldier).unwrap();
        assert!(
            matches!(walker.order, crate::units::Order::Move { goal: (6, 6) }),
            "{:?}",
            walker.order
        );
        assert_eq!(walker.garrison_into, None, "and stays outside");
    }

    /// Two citizens ordered into a garrison with room for two walk over and vanish, leaving no
    /// body, and the count reaches two; a third is refused and stays outside, alive. A last tier
    /// other than the Capitol and the Improved Granary accepts nobody.
    #[test]
    fn citizens_enter_a_garrison_until_it_is_full() {
        let mut fixture = Fixture::new();
        // A Capitol (41): a last tier, with no garrison tech, takes citizens.
        fixture.classes.resize(42, fixture.classes[4]);
        fixture.classes[41].garrison_capacity = 2;
        fixture.classes[41].garrison_tech = -1;
        fixture.classes[2].can_garrison = true;
        fixture.classes[2].population = 1;
        let mut world = fixture.world(5);
        assert_eq!(world.garrison_upgrade(1, 41), (None, true), "the Capitol accepts");
        let hall = world.spawn(1, 41, 6.5, 6.5, None).unwrap();
        let citizens: [u32; 3] =
            core::array::from_fn(|i| world.spawn(1, 2, 2.5 + i as f32, 3.5, None).unwrap());
        for (sequence, unit) in (0u32..).zip(citizens) {
            let action = Action::Garrison { unit, container: hall };
            world.submit(Command { tick: 0, player: 1, sequence, action }).unwrap();
        }
        for _ in 0..400 {
            world.step();
        }
        assert_eq!(world.unit(hall).unwrap().garrison, 2, "two entered");
        let inside = citizens.iter().filter(|c| world.unit(**c).is_some_and(|u| !u.alive)).count();
        assert_eq!(inside, 2, "two are gone");
        assert!(
            citizens.iter().filter_map(|c| world.unit(*c)).all(|u| u.alive || u.held),
            "the entered leave no body on the map"
        );
        assert!(citizens.iter().any(|c| world.unit(*c).is_some_and(|u| u.alive)), "one outside");
        // The two that entered sounded `dbsounds` 0x86 at the garrison (`TryLoadUnit` 00614484),
        // and the refused one did not.
        let entered: std::vec::Vec<_> =
            world.noises().since(0).filter(|n| n.record == crate::noises::GARRISONED).collect();
        assert_eq!(entered.len(), 2, "each entry sounded");
        assert!((entered[0].at().0 - 6.5).abs() < 0.01, "at the garrison");
        let mut fixture = Fixture::new();
        fixture.classes[4].garrison_capacity = 2;
        fixture.classes[4].garrison_tech = -1;
        let world = fixture.world(5);
        assert_eq!(world.garrison_upgrade(1, 4), (None, false), "another last tier refuses");
    }

    /// A citizen carrying wood reaches a garrison that takes any resource (type 1): its load is
    /// credited first (`TryLoadUnit` 00614484 through 005e911a and 0062f4d3), then it enters.
    #[test]
    fn a_citizen_drops_off_its_load_before_it_enters() {
        let mut fixture = Fixture::new();
        fixture.classes.resize(42, fixture.classes[4]);
        fixture.classes[41].garrison_capacity = 2;
        fixture.classes[41].garrison_tech = -1;
        fixture.classes[2].can_garrison = true;
        fixture.classes[2].population = 1;
        let mut world = fixture.world(5);
        let hall = world.spawn(1, 41, 6.5, 6.5, None).unwrap();
        let citizen = world.spawn(1, 2, 5.5, 5.5, None).unwrap();
        let (index, host) = (world.index_of(citizen).unwrap(), world.index_of(hall).unwrap());
        (world.unit_mut(index).load, world.unit_mut(index).load_type) = (4, 3);
        let before = world.player(1).unwrap().stockpile[3];
        world.enter_garrison(index, host);
        assert_eq!(world.player(1).unwrap().stockpile[3], before + 4, "the wood credited");
        assert_eq!(world.unit(hall).unwrap().garrison, 1, "then it entered");
    }

    /// A full garrison becomes its next tier: the town center (class 4) with room for two and
    /// a garrison tech whose event names class 5 (kind 22) becomes class 5 when two citizens
    /// have entered, keeping its count and its share of health.
    #[test]
    fn a_full_garrison_becomes_its_next_tier() {
        let mut fixture = Fixture::new();
        let mut next = fixture.classes[4];
        next.hit_points *= 2;
        fixture.classes.push(next);
        fixture.classes[4].garrison_capacity = 2;
        fixture.classes[4].garrison_tech = 9300;
        fixture.classes[2].can_garrison = true;
        fixture.classes[2].population = 1;
        let effect =
            crate::effects::Effect { kind: 22, object: 4, target_object: 5, ..Default::default() };
        fixture.effects.push(effect);
        fixture.events.push(crate::effects::Event { first: 2, count: 1 });
        fixture.event_effects.push(2);
        let tech =
            crate::techs::Tech { id: 9300, research_event: 1, ..crate::techs::Tech::default() };
        fixture.techs.push(tech);
        fixture.techs.sort_by_key(|t| t.id);
        let mut world = fixture.world(5);
        assert_eq!(world.garrison_upgrade(1, 4), (Some(5), true), "class 5 next, accepting");
        let hall = world.spawn(1, 4, 6.5, 6.5, None).unwrap();
        let hall_slot = world.index_of(hall).unwrap();
        for (sequence, x) in [(0u32, 2.5f32), (1, 3.5)] {
            let unit = world.spawn(1, 2, x, 3.5, None).unwrap();
            let action = Action::Garrison { unit, container: hall };
            world.submit(Command { tick: 0, player: 1, sequence, action }).unwrap();
        }
        for _ in 0..400 {
            world.step();
        }
        let upgraded = world.units()[hall_slot as usize];
        assert_ne!(upgraded.id, hall, "a new unit, with a new id");
        assert_eq!(upgraded.class, 5, "the next tier");
        assert_eq!(upgraded.garrison, 2, "the count kept");
        assert_eq!(upgraded.hit_points, world.kind(1, 5).hit_points, "full health kept full");
    }

    /// A building made anew in a tick, filled by its garrison, given to another player or
    /// upgraded, is added to its owner once at the tick's end, so its class's tech counts once
    /// toward the next epoch (`EEPlayer::AddUnit` 005549d1, `CountTowardAdvance` 005bd9b8):
    /// NeoEE's count went from 2 to 3 as a Settlement became a Town Center (mixed game 5013,
    /// tick 2087), whichever place in the owner's list the new building takes.
    #[test]
    fn a_building_made_anew_counts_once_toward_the_next_epoch() {
        use crate::techs::Tech;
        for (way, others) in [(0, 0u32), (1, 0), (2, 0), (0, 126), (0, 127), (0, 128)] {
            let mut fixture = Fixture::new();
            fixture.make_room(256);
            fixture.players = 3;
            fixture.classes.push(fixture.classes[4]);
            fixture.classes[5].tech_id = 2500;
            let epoch = |id| Tech { id, advance_required: 200, ..Tech::default() };
            fixture.techs.splice(0..0, (0..4).map(epoch));
            let town = Tech { id: 2500, counts_toward_next_epoch: true, ..Tech::default() };
            let at = fixture.techs.partition_point(|t| t.id < town.id);
            fixture.techs.insert(at, town);
            let mut world = fixture.world(5);
            let class = if way == 1 { 5 } else { 4 };
            let hall = world.spawn(1, class, 6.5, 6.5, None).unwrap();
            for _ in 0..others {
                world.spawn(1, 1, 3.5, 3.5, None).unwrap();
            }
            let host = world.index_of(hall).unwrap();
            let owner = if way == 1 { 2 } else { 1 };
            let counted = |world: &crate::world::World<'_>| {
                let state = world.player_state(owner);
                state.epoch_progress[usize::from(state.epoch) + 1]
            };
            let before = counted(&world);
            world.added.ticking = true;
            match way {
                0 => world.upgrade_garrison(host, 5),
                1 => world.set_owner(host, owner),
                _ => assert_eq!(world.convert_units(1, 4, 5), None, "at the tick's end"),
            }
            assert_eq!(counted(&world), before, "nothing before the tick's end");
            world.list_pending();
            assert_eq!(counted(&world), before + 1, "way {way}, {others} others");
        }
    }

    /// A gatherer remembers the resource it last took from (`SetLastGatheredResource_005f0224`)
    /// and the delivery bonus reads it. A scripted citizen felling a tree remembers the tree; one
    /// carrying 20 gold it took from a mine three tiles from a town center holding five at the
    /// Settlement's rate of 0.2, sent there to drop off, credits 40. The remembered resource is
    /// saved, and the gatherer's death forgets it.
    #[test]
    fn deliveries_read_the_last_gathered_resource() {
        let prepare = |fixture: &mut Fixture| {
            fixture.classes.resize(44, crate::classes::Class::default());
            (fixture.classes[43].garrison_capacity, fixture.classes[43].garrison_bonus) = (5, 0.2);
            fixture.classes[5] = fixture.classes[3];
            fixture.classes[5].resource_type = 5;
        };
        crate::behavior::citizens::tests::with_two_worlds(prepare, |a, loaded| {
            let feller = a.spawn(0, 2, 4.5, 9.5, None).unwrap();
            let tree = a.spawn(1, 3, 5.5, 9.5, None).unwrap();
            let citizen = a.spawn(0, 2, 4.5, 6.5, None).unwrap();
            let mine = a.spawn(1, 5, 5.5, 6.5, None).unwrap();
            let hall = a.spawn(0, 4, 2.5, 6.5, None).unwrap();
            let at = a.index_of(hall).unwrap();
            a.unit_mut(at).garrison = 5;
            let action = Action::Gather { unit: feller, target: tree };
            a.submit(Command { tick: 0, player: 0, sequence: 0, action }).unwrap();
            for _ in 0..100 {
                a.step();
            }
            assert_eq!(a.unit(feller).unwrap().last_gathered, Some(tree), "a take remembers it");
            let at = a.index_of(citizen).unwrap();
            let carrier = a.unit_mut(at);
            (carrier.load, carrier.load_type, carrier.last_gathered) = (20, 5, Some(mine));
            let action = Action::DropOff { unit: citizen, building: hall };
            let tick = a.tick();
            a.submit(Command { tick, player: 0, sequence: 1, action }).unwrap();
            for _ in 0..400 {
                a.step();
            }
            assert_eq!(a.player(0).unwrap().stockpile[5], 40, "the load doubled");
            let mut bytes = std::vec![0u8; 1 << 20];
            let length = crate::save::save(a, &mut bytes).unwrap() as usize;
            crate::save::load(loaded, &bytes[..length]).unwrap();
            crate::digest::assert_alike(loaded, a);
            assert_eq!(
                loaded.unit(citizen).unwrap().last_gathered,
                Some(mine),
                "the save keeps it"
            );
            let at = a.index_of(citizen).unwrap();
            a.unit_mut(at).hit_points = 0;
            a.kill(at);
            assert_eq!(a.unit(citizen).unwrap().last_gathered, None, "death forgets it");
        });
    }

    /// The delivery bonus: a mined load next to a building holding seven garrisoned gains five
    /// at the Settlement's rate and two at the Town Center's (10 gold become 13); out of reach,
    /// nothing; farm food at an Improved Granary holding eight gains the Granary's rate on all
    /// eight (10 food become 12), and holding thirty, the Improved Granary's on the next twelve
    /// and nothing on the rest (100 food become 148); food from elsewhere, nothing. A simple
    /// object (a mine) is measured at its tile's corner: one whose tile begins 4.3 tiles off is in
    /// reach, though its middle is 5 off.
    #[test]
    fn garrisons_add_to_deliveries() {
        let mut fixture = Fixture::sized(12);
        fixture.classes.resize(699, crate::classes::Class::default());
        for (class, capacity, rate) in
            [(43, 5, 0.05), (35, 15, 0.025), (41, 50, 0.015), (52, 8, 0.03), (698, 20, 0.02)]
        {
            fixture.classes[class].garrison_capacity = capacity;
            fixture.classes[class].garrison_bonus = rate;
        }
        for class in [35, 42, 698] {
            (fixture.classes[class].present, fixture.classes[class].unit_class) = (true, 2);
        }
        let world = fixture.world(5);
        let unit = |class: u16, x: f32, garrison: u32| crate::units::Unit {
            class,
            x,
            y: 5.5,
            garrison,
            alive: true,
            ..crate::units::Unit::default()
        };
        let (hall, mine, far) = (unit(35, 5.5, 7), unit(3, 7.5, 0), unit(3, 15.5, 0));
        assert_eq!(world.with_garrison_bonus((&hall, Some(&mine)), (5, 10)), 13, "mined nearby");
        assert_eq!(world.with_garrison_bonus((&hall, Some(&far)), (5, 10)), 10, "out of reach");
        let (granary, farm) = (unit(698, 5.5, 8), unit(42, 6.5, 0));
        assert_eq!(world.with_garrison_bonus((&granary, Some(&farm)), (2, 10)), 12, "farm food");
        assert_eq!(world.with_garrison_bonus((&granary, Some(&mine)), (2, 10)), 10, "other food");
        let full = unit(698, 5.5, 30);
        assert_eq!(world.with_garrison_bonus((&full, Some(&farm)), (2, 100)), 148, "two tiers");
        let simple = !crate::units::is_complex(&world.rules.classes[3], 3);
        assert!(simple, "a mine has no body");
        let corner = crate::units::Unit { y: 8.5, ..unit(3, 9.5, 0) };
        assert_eq!(world.with_garrison_bonus((&hall, Some(&corner)), (5, 10)), 13, "its corner");
        let far_farm = unit(42, 12.5, 0);
        let far = world.with_garrison_bonus((&granary, Some(&far_farm)), (2, 10));
        assert_eq!(far, 10, "a farm out of reach earns nothing (`DeliverResources` measures it)");
    }
}
