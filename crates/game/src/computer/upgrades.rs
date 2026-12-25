//! The civilization manager's town upgrades (`notes/computer_players.md` 3.3.6): a Settlement
//! filled with citizens until its garrison makes it a Town Center (`UpgradeTownCenter`
//! 0046e51e, every attribute 99 minutes), and a Town Center made a Capitol the same way
//! (`UpgradeCapitol` 0046e817, every attribute 100 minutes), both with the Build toggle and
//! the first expiry only arming the timer (`Update` 0046e2c7).
//!
//! - **The hold** **[sure]**: a building held (`+0x50`, `+0x54`) whose hit points fell below 1
//!   is let go (`FUN_0046df6b`, `FUN_0046e012`: the citizens whose order is its load are cleared
//!   of goals and set Idle). The original's garrison upgrade replaces the building with a new unit and
//!   kills the old one, so the hold ends with the upgrade; the port's upgrade keeps the unit and
//!   changes its class, so a hold also ends when the held unit is no longer of its class
//!   **[port]**.
//! - **The choice** **[sure]**: with nothing held and no Citizen or Female Citizen asked for
//!   (`FUN_0048e9d8` over the fourteen request lists), the resource centers' drop sites of the
//!   kind (Settlements, 0x2b, on the base's AI area and with no economy area effect,
//!   `FUN_005ec271(7)`; or Town Centers, 0x23, anywhere) are listed and one is drawn
//!   (`RandomIndex` 004605b6, one synchronized draw). With `room` its garrison's room, it is held
//!   when the citizens and fishing boats (`FUN_0048f819`) reach `round(room × 2.5)`
//!   (`DAT_00827940`) or the player can pay for `room` citizens (slot 32). The list is the
//!   centers' drop sites in the centers' order (`FUN_0043142d(i) + 0x14`), a site twice if two
//!   centers share it, finished or not **[sure, read 2026-12-03]**; the area-effect test never
//!   holds, as no area effect of kind 7 is ever applied (`crate::areas`). On an island map
//!   (characteristics bit 0) a Settlement may stand on any land whose free citizens
//!   (`FUN_0048f7cb`) at least fill its room **[sure]**.
//! - **The filling** (`GarrisonIdleCitizens` 0046ca7e) **[sure]**: the unit manager's
//!   Citizens and Female Citizens in their records' order (`CollectCitizens` 0048f725), while
//!   room is left, each one whose current action (`+0x1e8`, its id at `+0x24`, as
//!   `notes/actions.md` reads it) is Idle (5000) or waiting for an open position (4026), or, on
//!   an island map, that is free (so a gatherer too), on the
//!   building's area (`FUN_0041e111` on both anchors) and inside nothing (`+0x1d8`), is sent into
//!   the garrison; each takes one off the room. Room left over is added to the count directly
//!   (`AddGarrisonCount` 005e88c6 with `count + left`, which it adds only when that fits in the
//!   room: so the count becomes `2 × count + left`). When a citizen was sent the building waits
//!   for its count (12008), so a count made full here upgrades it at its own next updates
//!   (`crate::behavior::garrisons`). On an island map a Town Center sends nobody
//!   in: room left, the citizens for it are trained at once on its area when they can be paid
//!   for (`TrainRequest` 0049014f), else asked of the unit manager there (`RequestUnits`), and
//!   each new citizen rallies to it.
//! - **The rally** (`ChooseRally` 0046e0b9, `World::rally_to_held`): each new citizen goes to the
//!   held building, which upgrades when its count is already full (3.3.8).

use super::{Computer, Computers};
use crate::behavior::Target;
use crate::behavior::loads::First;
use crate::world::World;

/// The kinds held: a Settlement becomes a Town Center, a Town Center a Capitol.
const SETTLEMENT: u16 = 0x2b;
const TOWN_CENTER: u16 = 0x23;
/// Citizens per place of room that let a computer player hold a building (`DAT_00827940`).
const CITIZENS_PER_ROOM: f32 = 2.5;
/// The actions a citizen is taken from (`GarrisonIdleCitizens`): Idle and WaitForOpenPosition.
const WAIT_FOR_OPEN_POSITION: u16 = 4026;
/// Buildings a choice lists (port-only bound; the original's vector grows).
const CHOICES_MAX: usize = 64;
/// The most citizens the filling walks (port-only bound; a player's population is far less).
const FILED_MAX: usize = 2048;
const _: () = assert!(CITIZENS_PER_ROOM > 1.0, "more citizens than room");

impl Computers<'_> {
    /// The two upgrade timers, after the repair pass in the civilization manager's update.
    pub(super) fn upgrades(&self, computer: &mut Computer, world: &mut World<'_>, now: u32) {
        if !world.ai_toggle(computer.player, crate::world::AI_BUILD) {
            return;
        }
        if computer.upgrades.town_ms <= now {
            if computer.upgrades.town_ms != 0 {
                self.upgrade(computer, world, SETTLEMENT);
            }
            let minutes = u32::try_from(self.attributes[99].first.max(0)).unwrap_or(0);
            computer.upgrades.town_ms = now.saturating_add(minutes.saturating_mul(60_000));
        }
        if computer.upgrades.capitol_ms <= now {
            if computer.upgrades.capitol_ms != 0 {
                self.upgrade(computer, world, TOWN_CENTER);
            }
            let minutes = u32::try_from(self.attributes[100].first.max(0)).unwrap_or(0);
            computer.upgrades.capitol_ms = now.saturating_add(minutes.saturating_mul(60_000));
        }
        assert!(computer.upgrades.town_ms >= now || self.attributes[99].first < 0, "re-armed");
        assert!(computer.player != 0, "the world upgrades nothing");
    }

    /// `UpgradeTownCenter` (0046e51e) for `kind` Settlement, `UpgradeCapitol` (0046e817) for
    /// `kind` Town Center.
    fn upgrade(&self, computer: &mut Computer, world: &mut World<'_>, kind: u16) {
        let player = computer.player;
        let held =
            if kind == SETTLEMENT { computer.upgrades.town } else { computer.upgrades.capitol };
        let standing = |id: u32| world.unit(id).is_some_and(|u| u.alive && u.class == kind);
        let held = match held {
            Some(id) if !standing(id) => {
                release(world, player, id);
                None
            }
            held => held,
        };
        let asked = computer.requests[..usize::from(computer.request_count)].iter().any(|r| {
            !r.building
                && (r.class == crate::units::CITIZEN || r.class == crate::units::FEMALE_CITIZEN)
        });
        let chosen =
            if held.is_none() && !asked { self.choose(computer, world, kind) } else { held };
        if kind == SETTLEMENT {
            computer.upgrades.town = chosen;
        } else {
            computer.upgrades.capitol = chosen;
        }
        assert!(chosen.is_none_or(|id| world.unit(id).is_some()), "a unit of the table");
        assert!(kind == SETTLEMENT || kind == TOWN_CENTER, "two kinds");
    }

    /// The draw among the player's finished buildings of `kind` and the hold, which fills it;
    /// returns the building held.
    fn choose(&self, computer: &mut Computer, world: &mut World<'_>, kind: u16) -> Option<u32> {
        let player = computer.player;
        // An unset base passes the whole upgrade over (0046e51e, 0046e817), its draw too.
        if !world.base_set(player) {
            return None;
        }
        let home = world.area_at(computer.base);
        let mut choices = [0u32; CHOICES_MAX];
        let mut count = 0usize;
        // The resource centers in order, each one's drop site (`+0x14`) when it is of the kind
        // and, for a Settlement, on the base's AI area by its anchor tile (`FUN_0042c49a`).
        let centers = &world.centers[usize::from(player)];
        for center in &centers.centers[..usize::from(centers.count)] {
            let Some(unit) = world.unit(center.drop).filter(|u| u.class == kind) else { continue };
            let here = if kind == SETTLEMENT && self.island_map() {
                self.filled_by_the_free(world, unit)
            } else {
                kind != SETTLEMENT || anchor_area(world, unit) == home
            };
            if here {
                crate::room::push("buildings to fill", &mut choices, &mut count, unit.id);
            }
        }
        if count == 0 {
            return None;
        }
        let last = u32::try_from(count - 1).expect("a bounded list");
        let drawn = choices[crate::map::index(world.random_integer(0, last))];
        let building = *world.unit(drawn)?;
        let capacity = world.kind(player, building.class).garrison_capacity;
        let room = capacity.saturating_sub(building.garrison);
        #[allow(clippy::cast_precision_loss, reason = "a small room")]
        let wanted = crate::scalar::round_ties_even(room as f32 * CITIZENS_PER_ROOM);
        let epoch = world.player(player).map_or(0, |p| p.epoch);
        let citizens = self.citizens_and_boats(world, player, epoch);
        let citizen = super::build::tech_of(world, crate::units::CITIZEN).copied();
        let paid = room > 0
            && citizen.is_some_and(|t| {
                // Asked at the building it becomes, for a Settlement the Capitol (0046e51e
                // passes 0x29, 0046e817 0x23).
                let at = if kind == SETTLEMENT { crate::garrison::CAPITOL } else { TOWN_CENTER };
                super::training::affordable(world, player, (&t, Some(at)), room)
            });
        if i64::from(citizens) < i64::from(wanted) && !paid {
            return None;
        }
        if kind == TOWN_CENTER && self.island_map() {
            self.train_for(computer, world, &building);
        } else {
            self.fill(world, player, drawn);
        }
        assert!(count <= CHOICES_MAX, "bounded");
        assert!(building.owner == player, "its own building");
        Some(drawn)
    }

    /// On an island map, whether the free citizens on `settlement`'s land fill its room.
    fn filled_by_the_free(&self, world: &World<'_>, settlement: &crate::units::Unit) -> bool {
        let player = settlement.owner;
        let area = anchor_area(world, settlement);
        let capacity = world.kind(player, settlement.class).garrison_capacity;
        let free = self
            .filed_citizens(world, player)
            .filter(|u| super::build::free_citizen(player, (*u, true)))
            .filter(|u| anchor_area(world, u) == area)
            .count();
        assert!(self.island_map(), "asked on islands alone");
        assert!(free <= crate::units::UNIT_COUNT_MAX as usize, "units of the table");
        u32::try_from(free).is_ok_and(|f| capacity.saturating_sub(settlement.garrison) <= f)
    }

    /// `GarrisonIdleCitizens` (0046ca7e) for a Town Center on an island map: citizens for the
    /// room left, trained on its area when they can be paid for, else asked for there.
    fn train_for(&self, computer: &mut Computer, world: &mut World<'_>, hall: &crate::units::Unit) {
        let capacity = world.kind(hall.owner, hall.class).garrison_capacity;
        let mut left = capacity.saturating_sub(hall.garrison);
        let area = anchor_area(world, hall);
        let citizen = crate::units::CITIZEN;
        let tech = super::build::tech_of(world, citizen).copied();
        if left > 0
            && tech.is_some_and(|t| {
                let at = Some(TOWN_CENTER);
                super::training::affordable(world, hall.owner, (&t, at), left)
            })
        {
            left -= Self::train_request(computer, world, (citizen, left), (0, area)).unwrap_or(0);
        }
        if let (Ok(count), true) = (u8::try_from(left), left > 0) {
            self.request_units_at(computer, world, (citizen, count), (0, area));
        }
        assert!(left <= capacity, "no more than the room");
        assert!(hall.class == TOWN_CENTER, "a Settlement takes citizens in");
    }

    /// `GarrisonIdleCitizens` (0046ca7e): idle citizens on the building's area are sent in, one
    /// place each, and the room left is added to the count.
    fn fill(&self, world: &mut World<'_>, player: u8, host: u32) {
        let Some(building) = world.unit(host).copied() else { return };
        let capacity = world.kind(player, building.class).garrison_capacity;
        let mut left = capacity.saturating_sub(building.garrison);
        let area = anchor_area(world, &building);
        let mut filed = [0u32; FILED_MAX];
        let mut filed_count = 0usize;
        for unit in self.filed_citizens(world, player) {
            crate::room::push("citizens of a player", &mut filed, &mut filed_count, unit.id);
        }
        let mut sent = 0u32;
        for id in filed[..filed_count].iter().copied() {
            if left == 0 {
                break;
            }
            let Some(unit) = world.unit(id).copied() else { continue };
            let waiting = unit.action == crate::behavior::action::IDLE
                || unit.action == WAIT_FOR_OPEN_POSITION
                || self.island_map() && super::build::free_citizen(player, (&unit, true));
            if !unit.alive || unit.owner != player || !waiting || unit.held {
                continue;
            }
            if anchor_area(world, &unit) == area {
                world.order_garrison_after(player, unit.id, host, First::Clear);
                left -= 1;
                sent += 1;
            }
        }
        let Some(index) = world.index_of(host) else { return };
        let count = world.units[crate::map::index(index)].garrison;
        let added = count + left;
        if left > 0 && added <= capacity.saturating_sub(count) {
            world.units[crate::map::index(index)].garrison = count + added;
        }
        let full = world.units[crate::map::index(index)].garrison >= capacity;
        let (next, _) = world.garrison_upgrade(player, building.class);
        // A scripted building's goal, taken with the first citizen sent, finds its count met at
        // its own next updates and upgrades it (12007, `crate::behavior::garrisons`); one
        // without a script has no goal, so it is upgraded here **[port]**.
        let unscripted = building.action == 0;
        if let (true, true, Some(next)) = (full && unscripted, sent > 0, next) {
            world.upgrade_garrison(index, next);
        }
        assert!(world.units[crate::map::index(index)].garrison <= capacity, "within the room");
        assert!(sent <= capacity, "no more sent than room");
    }
}

impl World<'_> {
    /// The civilization manager's creation hook for a citizen (`ChooseRally` 0046e0b9, unit
    /// class 6): with a building held, the new citizen goes to it. With both a Settlement and
    /// a Town Center held, one fraction above 0.5 picks the Town Center. The held building
    /// takes a load-garrison goal unless it has one, and so waits for its count (12008); the
    /// citizen is sent to garrison it. A building whose count `GarrisonIdleCitizens` already
    /// filled (`AddGarrisonCount` with nobody sent) finds its count met at once
    /// (`GarrisonCostMet` 12009) and is upgraded (12007): this is how a held Settlement whose
    /// area had no idle citizen becomes a Town Center (`notes/computer_players.md` 3.3.8).
    /// A scripted building does so at its own updates; one without a script, which holds no
    /// goal, is upgraded here and the citizen sent to its tile **[port]**.
    ///
    /// `AddUnit` (005549d1) calls it through slot 48 (0043f702), which asks for the Active
    /// toggle: at the tick's end for a unit made or handed over in a tick, so the draw falls
    /// there; and for a citizen converted or given as for one trained.
    pub(crate) fn rally_to_held(&mut self, owner: u8, id: u32) {
        if !self.ai_toggle(owner, crate::world::AI_ACTIVE) {
            return;
        }
        let Some(computer) = self.computer_state.players[usize::from(owner)].as_ref() else {
            return;
        };
        let (town, capitol) = (computer.upgrades.town, computer.upgrades.capitol);
        let Some(unit) = self.unit(id).copied() else { return };
        if self.class_of(&unit).unit_class != CITIZEN_UNIT_CLASS {
            return;
        }
        let (host, kind) = match (town, capitol) {
            (None, None) => return,
            (Some(town), None) => (town, SETTLEMENT),
            (None, Some(capitol)) => (capitol, TOWN_CENTER),
            (Some(town), Some(capitol)) => {
                if self.random_quotient() > 0.5f32 {
                    (capitol, TOWN_CENTER)
                } else {
                    (town, SETTLEMENT)
                }
            }
        };
        let Some(building) = self.unit(host).copied().filter(|b| b.owner == owner) else {
            self.rally_to_replaced((owner, id), host);
            return;
        };
        // The hold outlives its building until the next look (`upgrade`), and nothing here asks
        // for its hit points.
        if !building.alive {
            self.rally_to_fallen(id, host);
            return;
        }
        // The original holds the replaced building, which the upgrade killed, until its next
        // look lets it go: a citizen sent to it finds no garrison. The port's upgrade keeps the
        // unit under its new class, which the hold no longer is.
        let upgraded = building.class != kind;
        let capacity = self.kind(owner, building.class).garrison_capacity;
        let (next, _) = self.garrison_upgrade(owner, building.class);
        let full = building.garrison >= capacity && capacity > 0;
        if upgraded || (full && building.action == 0) {
            if let (false, Some(next), Some(index)) = (upgraded, next, self.index_of(host)) {
                self.upgrade_garrison(index, next);
            }
            // The goal's meeting place, the building's low corner (`ComputeRendezvousPoint`
            // 006141b6).
            let (x, y) = self.anchor(&building);
            if let (Ok(x), Ok(y)) = (u16::try_from(x), u16::try_from(y)) {
                self.order_move(owner, id, (x, y));
            }
        } else {
            self.order_garrison_after(owner, id, host, First::Clear);
        }
        assert!(unit.owner == owner, "the owner's new citizen");
        assert!(building.owner == owner, "its own held building");
    }

    /// `ChooseRally` (0046e0b9) for a held building `host` made anew earlier in the tick
    /// (`UpgradeContainer` 006147b0): the hold still names the old one, killed but not yet
    /// deleted, and the hook asks for no hit points, so the new citizen takes its load like any
    /// other. The swaps at the end of the same tick let the hold go (0046d6ad) and every citizen
    /// bound for it, this one too: it stops, and joins the back of gatherer list 0 a second time,
    /// behind those let go before it **[sure: a party game parted 233 ticks after a load, when
    /// two citizens took each other's mines]**.
    fn rally_to_replaced(&mut self, (owner, citizen): (u8, u32), host: u32) {
        let Some((class, new)) = self.unit_swaps.replaced(host) else { return };
        let (Some(index), Some(new)) = (self.index_of(citizen), self.unit(new).copied()) else {
            return;
        };
        let unit = self.units[crate::map::index(index)];
        let own = self.unit_swaps.owner_of(host) == Some(owner);
        if !own || !unit.alive || !self.has_passenger_actions(&unit) {
            return;
        }
        // The new building stands where the old one did, on its own class's footprint.
        let (x, y) = self.kept_tile(&crate::units::Unit { class, ..new });
        let tile = (u16::try_from(x).expect("on the map"), u16::try_from(y).expect("on the map"));
        self.board_goal(index, (host, true), tile, First::Clear);
        assert!(self.index_of(host).is_none(), "the old one is no unit of the table");
        assert!(self.units[crate::map::index(index)].id == citizen, "the same citizen");
    }
}

#[cfg(test)]
impl Computer {
    /// Holds Settlement `id`, for tests elsewhere.
    pub(crate) fn hold_town_for_test(&mut self, id: u32) {
        self.upgrades.town = Some(id);
    }

    /// The Settlement held, for tests elsewhere.
    pub(crate) fn held_town_for_test(&self) -> Option<u32> {
        self.upgrades.town
    }
}

impl World<'_> {
    /// The civilization manager's part of the unit swaps (its slot 1, 0046d6ad, disassembled:
    /// missing from the export): at the first pair whose old unit is the Settlement held, or
    /// else the Town Center held, that hold is let go. On an island map (characteristics bit
    /// 0) the Settlement's end then asks for its garrison's worth of Citizens on its land
    /// ([`Self::ask_for_islanders`]).
    pub(crate) fn release_replaced(&mut self, player: u8, pairs: &[(u32, u32)]) {
        let slot = usize::from(player);
        assert!(slot < crate::world::PLAYER_COUNT_MAX, "a player slot");
        let Some(computer) = &self.computer_state.players[slot] else { return };
        let held = computer.upgrades;
        let first = pairs
            .iter()
            .map(|p| p.0)
            .find(|old| *old != 0 && (held.town == Some(*old) || held.capitol == Some(*old)));
        let Some(old) = first else { return };
        release(self, player, old);
        let upgrades = &mut self.computer_state.players[slot].as_mut().expect("kept").upgrades;
        if upgrades.town == Some(old) {
            upgrades.town = None;
            let pair = pairs.iter().find(|p| p.0 == old).expect("found above");
            self.ask_for_islanders(player, *pair);
        } else {
            upgrades.capitol = None;
        }
        assert!(
            self.computer_state.players[slot]
                .as_ref()
                .is_some_and(|c| c.upgrades.town != Some(old)),
            "let go"
        );
    }

    /// The end of 0046d6ad for the held Settlement `old`, replaced by `new`, on an island map:
    /// `RequestUnits(0x20, class+0x550, 0, area)`, the class and the anchor tile being the old
    /// unit's. The port's new unit stands in its slot, at its point, so the Settlement is that
    /// unit under its old class. Only with a kit lent (`World::answer_kit`), which knows the
    /// map.
    fn ask_for_islanders(&mut self, player: u8, (old, new): (u32, u32)) {
        let Some(kit) = self.answer_kit else { return };
        let mut computers = kit.computers();
        let Some(unit) = self.unit(old).or_else(|| self.unit(new)).copied() else { return };
        if !computers.island_map() || usize::from(SETTLEMENT) >= self.rules.classes.len() {
            return;
        }
        computers.load_player(self, player);
        let settlement = crate::units::Unit { class: SETTLEMENT, ..unit };
        let area = anchor_area(self, &settlement);
        let room = u8::try_from(self.kind(player, SETTLEMENT).garrison_capacity).unwrap_or(u8::MAX);
        let slot = usize::from(player);
        let Some(mut computer) = self.computer_state.players[slot] else { return };
        if room > 0 {
            let citizens = (crate::units::CITIZEN, room);
            computers.request_units_at(&mut computer, self, citizens, (0, area));
        }
        self.computer_state.players[slot] = Some(computer);
        assert!(computer.player == player, "its own manager");
        assert!(computer.upgrades.town != Some(old), "the hold let go first");
    }
}

/// Unit class 6, the citizens (`class+0x4b4`), the only units `ChooseRally` sends.
const CITIZEN_UNIT_CLASS: i32 = 6;

/// Lets a held building go (`FUN_0046df6b`, `FUN_0046e012`): the player's citizens whose order
/// (`+0x1ec`) is its load (`EEUGLoadGarrison`, its container `+0x50` the building, 0046dfac to
/// 0046dfd3) are cleared of goals and set Idle. The building's set is not asked: one sent
/// elsewhere since is in it still, and goes on. They go in `CollectCitizens`' order (0048f725),
/// the Female Citizens' record and then the Citizens'. The order is seen: each one's idle
/// animation takes two draws, which one and how far into its delay (0061ad41) **[sure: a mixed
/// game, let go at tick 9,007, parted at 9,033 when the first of three idled out]**.
fn release(world: &mut World<'_>, player: u8, host: u32) {
    use crate::units::{CITIZEN, FEMALE_CITIZEN};
    let next = |world: &World<'_>| {
        let mut filed =
            [FEMALE_CITIZEN, CITIZEN].into_iter().flat_map(|class| world.record(player, class));
        filed.find(|id| world.unit(*id).is_some_and(|u| u.alive && ordered_into(world, u, host)))
    };
    // Each pass lets one go, so the first left is the next in the list.
    for _ in 0..world.units().len() {
        let Some(index) = next(world).and_then(|id| world.index_of(id)) else { break };
        world.units[crate::map::index(index)].garrison_into = None;
        world.clear_goals(index);
        world.enter(index, crate::behavior::action::IDLE);
    }
    assert!(player != 0, "the world holds nothing");
    assert!(next(world).is_none(), "every citizen let go");
}

/// Whether `unit`'s order is the load of garrison `host`: the clone itself, or the walk that
/// stands for it (`crate::save_record::boarding`).
fn ordered_into(world: &World<'_>, unit: &crate::units::Unit, host: u32) -> bool {
    assert!(host != 0, "a unit id");
    assert!(unit.alive, "a living citizen");
    let order = crate::save_record::boarding(world, unit, unit.order_goal());
    matches!(order.target, Target::Board { container, garrison: true, .. } if container == host)
}

/// The area of `unit`'s anchor tile (`+0x1c`, `+0x20`: `FUN_0041e111`, `FUN_0042c49a`), 0
/// off the map.
pub(super) fn anchor_area(world: &World<'_>, unit: &crate::units::Unit) -> u16 {
    let anchor = super::centers::object_tile(world, unit);
    let area = super::expansion::on_map(world, anchor).map_or(0, |t| world.area_at(t));
    assert!(anchor.0 >= 0 && anchor.1 >= 0, "an anchor on the map's side");
    assert!(area != u16::MAX, "an area the flood labelled");
    area
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::super::{ATTRIBUTE_COUNT, Attribute, Computers, Difficulty, Roster};
    use crate::world::tests::Fixture;
    use std::vec::Vec;

    const ROSTER: Roster =
        Roster { citizen: 2, town_center: 4, house: None, barracks: None, soldiers: [None; 4] };

    /// A Settlement (0x2b) with room for three and the Citizen (0x20) that may garrison.
    fn settlement() -> Fixture {
        let mut fixture = Fixture::sized(24);
        fixture.classes.resize(0x30, crate::classes::Class::default());
        let hall = fixture.classes[4];
        fixture.classes[usize::from(super::SETTLEMENT)] =
            crate::classes::Class { garrison_capacity: 3, unit_class: 2, ..hall };
        fixture.classes[usize::from(crate::units::CITIZEN)] =
            crate::classes::Class { can_garrison: true, ..fixture.classes[2] };
        fixture
    }

    /// The first expiry only arms the timer; at the next, the one Settlement among the centers'
    /// drop sites is drawn and held, the idle citizens on its land sent in (the busy one left), and the room left over added to
    /// the count. When the held Settlement falls the hold is let go and its citizens stop.
    /// Two runs end alike.
    #[test]
    fn a_settlement_is_held_and_filled() {
        let mut attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        attributes[99] = Attribute { first: 5, second: 0, third: 0.0 };
        attributes[100] = Attribute { first: 60, second: 0, third: 0.0 };
        let mut runs = Vec::new();
        for _ in 0..2 {
            let mut fixture = settlement();
            let mut world = fixture.world(3);
            world.spawn(1, 4, 20.5, 24.5, None).unwrap();
            let town = world.spawn(1, super::SETTLEMENT, 28.5, 24.5, None).unwrap();
            let idle = world.spawn(1, crate::units::CITIZEN, 24.5, 24.5, None).unwrap();
            let busy = world.spawn(1, crate::units::CITIZEN, 24.5, 26.5, None).unwrap();
            let at = world.index_of(idle).unwrap();
            world.units[crate::map::index(at)].action = crate::behavior::action::IDLE;
            world.set_stockpile(1, [0, 0, 100, 100, 100, 100, 100]);
            let computers = Computers::new(&world, 1 << 1, &attributes, ROSTER, Difficulty::Medium);
            computers.start(&mut world); // the unit manager's records
            // The choice lists the resource centers' drop sites: a center whose drop site is the
            // Settlement, and another whose drop site is the Town Center, not of the kind.
            let hall = world.units().iter().find(|u| u.class == 4).unwrap().id;
            let centers = &mut world.centers[1];
            centers.centers[0] = super::super::centers::Center { drop: hall, ..centers.centers[0] };
            centers.centers[1] = super::super::centers::Center { drop: town, ..centers.centers[1] };
            centers.count = 2;
            let mut computer = computers.computer(&world, 1);
            computers.upgrades(&mut computer, &mut world, 1000);
            assert_eq!(computer.upgrades.town, None, "the first expiry only arms it");
            assert_eq!(computer.upgrades.town_ms, 301_000, "five minutes on");
            computers.upgrades(&mut computer, &mut world, 301_000);
            assert_eq!(computer.upgrades.town, Some(town), "the only Settlement held");
            assert_eq!(world.unit(idle).unwrap().garrison_into, Some(town), "the idle one sent");
            assert_eq!(world.unit(busy).unwrap().garrison_into, None, "the busy one left");
            assert_eq!(world.unit(town).unwrap().garrison, 2, "the room left over counted");
            let index = world.index_of(town).unwrap();
            world.units[crate::map::index(index)].hit_points = 0;
            world.kill(index);
            computers.upgrades(&mut computer, &mut world, 601_000);
            assert_eq!(computer.upgrades.town, None, "let go");
            assert_eq!(world.unit(idle).unwrap().garrison_into, None, "its citizen stopped");
            runs.push(world.checksum());
        }
        assert_eq!(runs[0], runs[1], "the same game twice");
    }

    /// A citizen's order to go into garrison `town`.
    fn load_into(town: u32) -> crate::behavior::Goal {
        use crate::behavior::Target;
        let own = crate::behavior::OwnSet::LISTED;
        let target = Target::Board { container: town, x: 28, y: 24, garrison: true, own };
        crate::behavior::Goal { target, player: true, attempts: 0 }
    }

    /// Who is let go goes by the order each citizen is at (`+0x1ec`, 0046dfac), not by the
    /// building's set: one given another order since is in the set still and goes on with it,
    /// its load waiting behind; one still at the load is let go though the set was emptied
    /// (00613419); and one at the load of another building goes on.
    #[test]
    fn a_citizen_sent_elsewhere_is_not_let_go() {
        use crate::units::CITIZEN;
        let mut fixture = settlement();
        let mut world = fixture.world(3);
        let town = world.spawn(1, super::SETTLEMENT, 28.5, 24.5, None).unwrap();
        let other = world.spawn(1, super::SETTLEMENT, 34.5, 24.5, None).unwrap();
        let [away, emptied, elsewhere] =
            [20.5, 22.5, 24.5].map(|x| world.spawn(1, CITIZEN, x, 24.5, None).unwrap());
        let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        let roster = Roster { citizen: CITIZEN, ..ROSTER };
        let computers = Computers::new(&world, 1 << 1, &attributes, roster, Difficulty::Medium);
        computers.start(&mut world); // the unit manager's records
        let walk = crate::behavior::Target::location(5, 6);
        let walk = crate::behavior::Goal { target: walk, player: true, attempts: 0 };
        let orders = [(away, walk, Some(town)), (emptied, load_into(town), None)];
        for (id, goal, set) in orders.into_iter().chain([(elsewhere, load_into(other), Some(town))])
        {
            let at = world.index_of(id).unwrap();
            let unit = world.unit_mut(at);
            (unit.goal, unit.garrison_into) = (goal, set);
        }
        super::release(&mut world, 1, town);
        let after = [away, emptied, elsewhere].map(|id| *world.unit(id).unwrap());
        assert_eq!(after[0].goal, walk, "it goes on with its walk");
        assert_eq!(after[0].garrison_into, Some(town), "and is in the set still");
        assert!(!after[1].goal.is_some(), "let go, in no set");
        assert_eq!(after[2].goal, load_into(other), "bound for the other building");
    }

    /// The citizens let go are set Idle in `CollectCitizens`' order (0048f725), the women
    /// first: with a man made before her also bound for the Settlement, the woman's idle
    /// animation takes the same two draws as when she goes alone. A soldier bound for it is
    /// none of the citizens and goes on.
    #[test]
    fn the_women_are_let_go_first() {
        use crate::units::{CITIZEN, FEMALE_CITIZEN};
        let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        let mut idles = Vec::new();
        for man_bound in [false, true] {
            let mut fixture = settlement();
            for which in [crate::animation::IDLE, crate::animation::IDLE_ALTERNATE] {
                let citizen = &mut fixture.classes[usize::from(CITIZEN)];
                citizen.animations[usize::from(which)].loop_delay_milliseconds = 9000;
            }
            let women = usize::from(FEMALE_CITIZEN);
            fixture.classes.resize(women + 1, crate::classes::Class::default());
            fixture.classes[women] = fixture.classes[usize::from(CITIZEN)];
            let mut world = fixture.world(3);
            let town = world.spawn(1, super::SETTLEMENT, 28.5, 24.5, None).unwrap();
            let [man, woman, soldier] = [(CITIZEN, 20.5), (FEMALE_CITIZEN, 22.5), (2, 24.5)]
                .map(|(class, x)| world.spawn(1, class, x, 24.5, None).unwrap());
            let roster = Roster { citizen: CITIZEN, ..ROSTER };
            let computers = Computers::new(&world, 1 << 1, &attributes, roster, Difficulty::Medium);
            computers.start(&mut world); // the unit manager's records
            for (id, bound) in [(man, man_bound), (woman, true), (soldier, true)] {
                let at = world.index_of(id).unwrap();
                let unit = world.unit_mut(at);
                unit.garrison_into = bound.then_some(town);
                if bound {
                    unit.goal = load_into(town);
                }
                unit.animation = crate::animation::WALK;
            }
            super::release(&mut world, 1, town);
            let bound = [man, woman, soldier].map(|id| world.unit(id).unwrap().garrison_into);
            assert_eq!(bound, [None, None, Some(town)], "the citizens alone");
            let unit = world.unit(woman).unwrap();
            assert!(unit.animation_held, "idling");
            idles.push((unit.animation, unit.frame_milliseconds));
        }
        assert_eq!(idles[0], idles[1], "the first two draws are hers");
    }

    /// A citizen trained in the tick the held Settlement is made anew, after it (0046e0b9): the
    /// hold names the old building still, so it is sent there like any other, and the swaps at the
    /// tick's end let it go with the one already bound (0046df6b, in the record's order). Each
    /// joins the back of gatherer list 0 as it stops (0048b344), so the new citizen, listed at
    /// its birth before, ends behind the other, as in NeoEE (a party game's citizens 09000306 and
    /// 0900053c, tick 168 after the load).
    #[test]
    fn a_citizen_trained_as_the_held_settlement_is_made_anew_is_let_go_last() {
        use crate::behavior::loads::tests::{PASSENGER, storage, table};
        use crate::units::CITIZEN;
        let (mut idle, mut rider) = (storage(4), storage(32));
        let tables = [table(b"", &mut idle), table(PASSENGER, &mut rider)];
        let stances = [crate::behavior::Stance::default()];
        let mut fixture = settlement();
        fixture.classes[usize::from(super::TOWN_CENTER)] =
            fixture.classes[usize::from(super::SETTLEMENT)];
        let citizen = &mut fixture.classes[usize::from(CITIZEN)];
        (citizen.unit_class, citizen.behavior_group) = (super::CITIZEN_UNIT_CLASS, 1);
        let mut world = fixture.world(3);
        world.set_behaviors(crate::behavior::Behaviors { tables: &tables, stances: &stances });
        let town = world.spawn(1, super::SETTLEMENT, 28.5, 24.5, None).unwrap();
        let bound = world.spawn(1, CITIZEN, 20.5, 24.5, None).unwrap();
        let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        let roster = Roster { citizen: CITIZEN, ..ROSTER };
        let computers = Computers::new(&world, 1 << 1, &attributes, roster, Difficulty::Medium);
        computers.start(&mut world);
        world.ai_toggles[1] |= crate::world::AI_ACTIVE;
        let computer = world.computer_state.players[1].as_mut().unwrap();
        (computer.updated, computer.upgrades.town) = (true, Some(town));
        world.gatherers[1].add(bound, 0);
        let at = world.index_of(bound).unwrap();
        world.board_goal(at, (town, true), (28, 24), super::First::Clear);
        world.added.ticking = true;
        let host = world.index_of(town).unwrap();
        world.upgrade_garrison(host, super::TOWN_CENTER);
        let born = world.spawn_made(1, CITIZEN, (24.5, 26.5)).unwrap();
        let listed = |world: &crate::world::World<'_>| {
            let mut members = [0u32; crate::computer::gatherers::LISTED_MAX];
            let count = world.gatherers[1].members(0, &mut members);
            members[..count].to_vec()
        };
        assert_eq!(listed(&world), [bound, born], "listed at its birth");
        world.add_pending_units();
        let sent = world.unit(born).unwrap();
        assert!(super::ordered_into(&world, sent, town), "sent to the old Settlement");
        world.added.ticking = false;
        world.apply_unit_swaps();
        assert_eq!(listed(&world), [bound, born], "let go in the record's order, the born last");
        for id in [bound, born] {
            let unit = world.unit(id).unwrap();
            assert_eq!((unit.goal.is_some(), unit.garrison_into), (false, None), "let go");
            assert_eq!(unit.action, crate::behavior::action::IDLE, "stopped");
        }
    }

    /// The held Settlement replaced (0046d6ad): the hold ends, and on an island map its
    /// garrison's worth of Citizens, three, is asked for on its own land. On another map, or
    /// when the unit replaced is not the one held, nothing is asked.
    #[test]
    fn a_replaced_settlement_on_an_island_asks_for_citizens() {
        let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        for (island, held) in [(1, true), (0, true), (1, false)] {
            let mut fixture = settlement();
            let hall = fixture.classes[usize::from(super::SETTLEMENT)];
            fixture.classes[usize::from(super::TOWN_CENTER)] =
                crate::classes::Class { garrison_capacity: 8, ..hall };
            fixture.classes[usize::from(crate::units::CITIZEN)].tech_id = 9300;
            fixture.techs.push(crate::techs::Tech {
                id: 9300,
                object: i32::from(crate::units::CITIZEN),
                producers: [i32::from(super::TOWN_CENTER), 0, 0, 0],
                producer_count: 1,
                ..crate::techs::Tech::default()
            });
            fixture.techs.sort_by_key(|t| t.id);
            let mut world = fixture.world(3);
            world.analyze_map();
            world.spawn(1, super::TOWN_CENTER, 12.5, 20.5, None).unwrap();
            let town = world.spawn(1, super::SETTLEMENT, 30.5, 24.5, None).unwrap();
            let next = world.spawn(1, super::TOWN_CENTER, 36.5, 24.5, None).unwrap();
            let mut computers =
                Computers::new(&world, 1 << 1, &attributes, ROSTER, Difficulty::Medium);
            computers.set_map_characteristics(island);
            computers.start(&mut world);
            computers.lend(&mut world);
            let hold = if held { town } else { next };
            world.computer_state.players[1].as_mut().unwrap().hold_town_for_test(hold);
            world.release_replaced(1, &[(town, next)]);
            let computer = computers.computer(&world, 1);
            assert_eq!(computer.upgrades.town, (!held).then_some(next), "the hold");
            let asks = island == 1 && held;
            assert_eq!(computer.request_count, u16::from(asks), "island {island}");
            if asks {
                let land = world.area_at(world.unit(town).unwrap().tile());
                let made = computer.requests[0];
                assert_eq!((made.class, made.count), (crate::units::CITIZEN, 3), "its room");
                assert_eq!((made.building, made.spot), (false, (0, land)), "on its land");
            }
        }
    }

    /// On an island map (characteristics bit 0): a Settlement whose land holds too few free
    /// citizens for its room is not listed, wherever the base is, and with a third gathering
    /// citizen there it is, and takes the gatherers in. A Town Center held sends nobody in:
    /// three citizens are trained on its own land at once, not at the two halls of the other
    /// land, when they can be paid for, else (held for eight citizens' sake) asked for there.
    #[test]
    fn an_island_fills_its_towns_otherwise() {
        let mut attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        attributes[99] = Attribute { first: 5, second: 0, third: 0.0 };
        attributes[100] = Attribute { first: 5, second: 0, third: 0.0 };
        for (hands, food) in [(2u8, 300), (3, 300), (8, 20)] {
            let mut fixture = settlement();
            let hall = fixture.classes[usize::from(super::SETTLEMENT)];
            fixture.classes[usize::from(super::TOWN_CENTER)] = hall;
            fixture.classes[usize::from(crate::units::CITIZEN)].tech_id = 9300;
            fixture.techs.push(crate::techs::Tech {
                id: 9300,
                costs: [0, 0, 10, 0, 0, 0, 0],
                object: i32::from(crate::units::CITIZEN),
                producers: [i32::from(super::TOWN_CENTER), 0, 0, 0],
                producer_count: 1,
                ..crate::techs::Tech::default()
            });
            fixture.techs.sort_by_key(|t| t.id);
            let mut world = fixture.world(3);
            // A channel of deep water between the lands.
            for x in 20..24 {
                for y in 0..world.map().side() {
                    world.map_mut().set_class(x, y, crate::map::TILE_CLASS_DEEP_WATER);
                }
            }
            world.analyze_map();
            world.spawn(1, super::TOWN_CENTER, 12.5, 20.5, None).unwrap();
            world.spawn(1, super::TOWN_CENTER, 12.5, 28.5, None).unwrap();
            let town = world.spawn(1, super::SETTLEMENT, 30.5, 24.5, None).unwrap();
            let far = world.spawn(1, super::TOWN_CENTER, 36.5, 24.5, None).unwrap();
            let citizens: Vec<u32> = (0..hands)
                .map(|at| {
                    let y = 28.5 + f32::from(at);
                    world.spawn(1, crate::units::CITIZEN, 32.5, y, None).unwrap()
                })
                .collect();
            for id in &citizens {
                // About some gathering action, neither idle nor waiting.
                let at = world.index_of(*id).unwrap();
                world.unit_mut(at).action = 4001;
            }
            world.set_stockpile(1, [0, 0, food, 0, 0, 0, 0]);
            let mut computers =
                Computers::new(&world, 1 << 1, &attributes, ROSTER, Difficulty::Medium);
            computers.set_map_characteristics(1);
            computers.start(&mut world);
            let centers = &mut world.centers[1];
            let first = centers.centers[0];
            centers.centers[0] = super::super::centers::Center { drop: town, ..first };
            centers.centers[1] = super::super::centers::Center { drop: far, ..first };
            centers.count = 2;
            let mut computer = computers.computer(&world, 1);
            computer.upgrades.town_ms = 1000;
            computer.upgrades.capitol_ms = u32::MAX;
            computers.upgrades(&mut computer, &mut world, 1000);
            let listed = hands > 2;
            assert_eq!(computer.upgrades.town, listed.then_some(town), "{hands} hands");
            for (at, id) in citizens.iter().enumerate() {
                let into = world.unit(*id).unwrap().garrison_into;
                assert_eq!(into, (listed && at < 3).then_some(town), "gatherers taken in");
            }
            computer.upgrades.capitol_ms = 1000;
            computers.upgrades(&mut computer, &mut world, 1000);
            assert_eq!(computer.upgrades.capitol, Some(far), "{food} food");
            if food == 300 {
                let queued = |id: u32| world.unit(id).unwrap().queue_length;
                assert_eq!((queued(far), computer.in_training), (3, 3), "trained on its land");
                assert_eq!(world.unit(far).unwrap().garrison, 0, "no count given");
            }
            if food == 20 {
                let land = world.area_at(world.unit(far).unwrap().tile());
                let asked = computer.requests[0];
                assert_eq!((asked.class, asked.count), (0x20, 3), "asked for instead");
                assert_eq!(asked.spot, (0, land), "on its land");
                assert!(computers.request_units_at(&mut computer, &world, (0x20, 2), (0, 7)));
                let joined = computer.requests[0];
                assert_eq!((joined.count, joined.spot), (5, (0, land)), "joined, its first area");
                computers.close_unfilled_slot(&mut computer, &mut world, 0x20);
                assert_eq!(computer.requests[0].count, 4, "taken off by its own area");
            }
        }
    }

    /// `ChooseRally` (0046e0b9): with a Settlement held, a new citizen is sent to garrison it
    /// while it has room; once `GarrisonIdleCitizens` has filled its count with nobody sent, the
    /// next new citizen finds the count met and the Settlement becomes a Town Center (its
    /// garrison tech's kind-22 effect), the citizen walking to it. A citizen born with nothing
    /// held is left alone. Two runs end alike.
    #[test]
    fn a_new_citizen_rallies_to_the_held_settlement() {
        let mut runs = Vec::new();
        for _ in 0..2 {
            let mut fixture = settlement();
            let town_center = usize::from(super::TOWN_CENTER);
            fixture.classes[town_center] = fixture.classes[usize::from(super::SETTLEMENT)];
            fixture.classes[usize::from(super::SETTLEMENT)].garrison_tech = 9300;
            fixture.classes[usize::from(crate::units::CITIZEN)].unit_class = 6;
            fixture.classes[usize::from(crate::units::CITIZEN)].population = 1;
            let effect = crate::effects::Effect {
                kind: 22,
                object: i32::from(super::SETTLEMENT),
                target_object: i32::from(super::TOWN_CENTER),
                ..Default::default()
            };
            fixture.effects.push(effect);
            fixture.events.push(crate::effects::Event { first: 2, count: 1 });
            fixture.event_effects.push(2);
            let tech = crate::techs::Tech { id: 9300, research_event: 1, ..Default::default() };
            fixture.techs.push(tech);
            fixture.techs.sort_by_key(|t| t.id);
            let mut world = fixture.world(3);
            let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
            let computers = Computers::new(&world, 1 << 1, &attributes, ROSTER, Difficulty::Medium);
            let town = world.spawn(1, super::SETTLEMENT, 28.5, 24.5, None).unwrap();
            world.computer_state.players[1] = Some(computers.computer(&world, 1));
            let free = world.spawn(1, crate::units::CITIZEN, 24.5, 24.5, None).unwrap();
            assert_eq!(world.unit(free).unwrap().garrison_into, None, "nothing held");
            world.computer_state.players[1].as_mut().unwrap().upgrades.town = Some(town);
            let sent = world.spawn(1, crate::units::CITIZEN, 24.5, 26.5, None).unwrap();
            assert_eq!(world.unit(sent).unwrap().garrison_into, Some(town), "sent in");
            let index = world.index_of(town).unwrap();
            world.units[crate::map::index(index)].garrison = 3;
            let walker = world.spawn(1, crate::units::CITIZEN, 24.5, 22.5, None).unwrap();
            assert_eq!(world.units()[index as usize].class, super::TOWN_CENTER, "upgraded");
            assert_eq!(world.unit(walker).unwrap().garrison_into, None, "no garrison to enter");
            let last = world.spawn(1, crate::units::CITIZEN, 22.5, 22.5, None).unwrap();
            let held = world.units()[index as usize].class;
            assert_eq!(held, super::TOWN_CENTER, "the hold has ended");
            assert_eq!(world.unit(last).unwrap().garrison_into, None, "not into the Town Center");
            runs.push(world.checksum());
        }
        assert_eq!(runs[0], runs[1], "the same game twice");
    }

    /// `ChooseRally` (0046e0b9) runs in slot 48 (0043f702), which `AddUnit` calls at the tick's
    /// end: a citizen made in a tick is sent to a held building only then, one fraction drawn
    /// when a Settlement and a Town Center are both held. With the Active toggle off it is
    /// not called: nobody is sent and nothing drawn.
    #[test]
    fn the_rally_waits_for_the_tick_s_end() {
        for active in [true, false] {
            let mut fixture = settlement();
            let hall = fixture.classes[usize::from(super::SETTLEMENT)];
            fixture.classes[usize::from(super::TOWN_CENTER)] = hall;
            fixture.classes[usize::from(crate::units::CITIZEN)].unit_class = 6;
            let mut world = fixture.world(3);
            let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
            let computers = Computers::new(&world, 1 << 1, &attributes, ROSTER, Difficulty::Medium);
            let town = world.spawn(1, super::SETTLEMENT, 28.5, 24.5, None).unwrap();
            let center = world.spawn(1, super::TOWN_CENTER, 12.5, 24.5, None).unwrap();
            computers.start(&mut world);
            let upgrades = &mut world.computer_state.players[1].as_mut().unwrap().upgrades;
            (upgrades.town, upgrades.capitol) = (Some(town), Some(center));
            if active {
                world.ai_toggles[1] |= crate::world::AI_ACTIVE;
            } else {
                world.ai_toggles[1] &= !crate::world::AI_ACTIVE;
            }
            world.added.ticking = true;
            let before = world.random_state();
            let id = world.spawn(1, crate::units::CITIZEN, 24.5, 26.5, None).unwrap();
            assert_eq!(world.unit(id).unwrap().garrison_into, None, "not yet");
            assert_eq!(world.random_state(), before, "nothing drawn at its birth");
            world.add_pending_units();
            world.added.ticking = false;
            let into = world.unit(id).unwrap().garrison_into;
            assert_eq!(into.is_some(), active, "sent at the tick's end");
            assert!(into.is_none_or(|h| h == town || h == center), "to one of the two");
            assert_eq!(world.random_state() != before, active, "one draw");
            // One made off the map is chosen for as well, at the tick's end too.
            world.added.ticking = true;
            world.spawn_made_off_map(1, crate::units::CITIZEN).unwrap();
            let before = world.random_state();
            world.add_pending_units();
            world.added.ticking = false;
            assert_eq!(world.random_state() != before, active, "its draw at the end");
        }
    }

    /// A computer player's slot 30 (00431401): its citizens may take 50 over its cap while it
    /// holds a Settlement or once its Capitol timer is armed, and only 1 otherwise; other
    /// classes always 1, and a person's citizens 1.
    #[test]
    fn a_computer_widens_its_citizens_allowance() {
        let mut fixture = settlement();
        let mut world = fixture.world(3);
        let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        let computers = Computers::new(&world, 1 << 1, &attributes, ROSTER, Difficulty::Medium);
        let town = world.spawn(1, super::SETTLEMENT, 28.5, 24.5, None).unwrap();
        world.computer_state.players[1] = Some(computers.computer(&world, 1));
        let citizen = crate::units::CITIZEN;
        assert_eq!(world.population_allowance(1, citizen), 1, "nothing held, no timer");
        world.computer_state.players[1].as_mut().unwrap().upgrades.town = Some(town);
        assert_eq!(world.population_allowance(1, citizen), 50, "a Settlement held");
        assert_eq!(world.population_allowance(1, crate::units::FEMALE_CITIZEN), 50);
        assert_eq!(world.population_allowance(1, super::SETTLEMENT), 1, "not a citizen");
        world.computer_state.players[1].as_mut().unwrap().upgrades.town = None;
        world.computer_state.players[1].as_mut().unwrap().upgrades.capitol_ms = 60_000;
        assert_eq!(world.population_allowance(1, citizen), 50, "the Capitol timer armed");
        assert_eq!(world.population_allowance(2, citizen), 1, "a person's");
    }
}
