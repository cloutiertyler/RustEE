//! Why the world would ignore a person's order, asked before it is sent: the tests the orders'
//! `Execute`s make, in their order, read without changing anything. The original's messages
//! return silently when a test fails; the app shows the person the interface's side of a
//! refusal (a dithered square, a red ghost, `crate::can_build`'s text), and the scripted
//! campaign runner logs these reasons where a person would have seen them
//! (`notes/private/campaigns.md` 5).
//!
//! Each query walks the same tests as its order, in the same order, so it answers `None` exactly
//! when the order would be taken (the tests below pin the build and the train against their
//! orders):
//!
//! - a Build ([`World::command_build`], then `EEMBuildUnit::Execute`'s own tests in
//!   `World::order_build_appended`): no second town centre while one trains Citizens, the
//!   placement test on the named tile ([`World::placement_refusal`], ordered), the unit the
//!   sender's own, the class known, its tech known and available, the unit a builder whose
//!   class produces the tech, the footprint on the grid, and the price;
//! - a Train (`World::order_train`): the building the sender's own, the class and its tech
//!   known and available, made by the tech and produced by the building, room in the queue, a
//!   limited unit under its limit, and the price at the building;
//! - a Research (`World::order_research`): the building, the tech known, a research (making no
//!   unit) the building produces, room, not researched, available, not queued elsewhere, and
//!   the price at the building;
//! - a Load (`EEMLoadTransport::Execute`, `World::order_load_list`): both units the sender's
//!   own, distinct, and the transport able to carry the unit (one it cannot carry is not
//!   refused outright but walks to the transport instead of boarding, `crate::group_load`);
//! - a Cast on a tile (`EEMCastCalamity::Execute` 004b455d, `World::order_cast`): the caster
//!   the sender's own, the tech a known power, the caster's power
//!   enough and its class a producer of the tech, room for another power, a power cast on a
//!   tile, the tile on the map, explored and not immune (`CanCast` 004a8952), and the power's
//!   own site test (`World::cast_refusal`, beside the order it mirrors).

use crate::units::LIMITED_UNIT_KIND;
use crate::world::{STOCKPILE_SLOTS, World};

pub use crate::placement_test::Unplaceable;

/// Why an order would be ignored.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// The unit is not the sender's own living, free unit (or no longer exists).
    NotOwned,
    /// The class or tech is not in the rules.
    Unknown,
    /// The tech is not available to the player now (not reached, or disabled).
    Unavailable,
    /// A town centre while the player has one that trains Citizens.
    SecondTownCentre,
    /// The tile fails the placement test.
    Unplaceable(Unplaceable),
    /// The unit cannot build (no work rate).
    NotABuilder,
    /// The unit's class does not produce the tech, or the tech makes another object.
    NotProduced,
    /// The footprint would leave the map's grid.
    OffGrid,
    /// The stockpile cannot pay the price.
    Unaffordable,
    /// A limited unit (a hero) is at its limit, alive or in production.
    LimitedFull,
    /// The tech is researched already.
    Researched,
    /// The tech waits in a queue already.
    Queued,
    /// The order names one unit twice.
    Itself,
    /// The transport cannot carry the unit (its kind, area or the unit's own passengers).
    CannotCarry,
    /// The caster has too little power (mana) for the power's cost.
    NoMana,
    /// The world holds as many powers in play as it can.
    PowersFull,
    /// The power is cast on a unit, not on a tile.
    CastOnUnit,
    /// The player has not explored the tile (`CanCast` 004a8952's first refusal).
    NotExplored,
    /// An area immune to powers covers the tile (`CanCast`'s second refusal).
    Immune,
    /// The power's own site test refuses the tile (its class's slot 19).
    PowerSite,
}

impl World<'_> {
    /// Why `player`'s Build of `class` with its corner at `tile` by `unit` would be ignored.
    pub fn build_refusal(
        &self,
        player: u8,
        unit: u32,
        (class, tile): (u16, (u16, u16)),
    ) -> Option<Refused> {
        if self.trains_citizens(class) && self.citizen_producers(player) > 0 {
            return Some(Refused::SecondTownCentre);
        }
        let placer = self.placer(Some(player), false);
        let at = (i32::from(tile.0), i32::from(tile.1));
        if let Some(why) = self.placement_refusal(&placer, class, at, true) {
            return Some(Refused::Unplaceable(why));
        }
        let Some(index) = self.owned(player, unit) else { return Some(Refused::NotOwned) };
        let builder = self.units[crate::map::index(index)];
        let Some(kind) = self.rules.classes.get(usize::from(class)).filter(|c| c.present) else {
            return Some(Refused::Unknown);
        };
        let Some(tech) = crate::techs::find(self.rules.techs, kind.tech_id) else {
            return Some(Refused::Unknown);
        };
        if !self.available(player, tech) {
            return Some(Refused::Unavailable);
        }
        let size = kind.tile_size.clamp(1, 16);
        let fits = |at: u16| u32::from(at).checked_add(size).is_some_and(|e| e <= self.map.side());
        let refused = if self.class_of(&builder).work_rate <= 0.0 {
            Some(Refused::NotABuilder)
        } else if tech.object != i32::from(class) || !tech.produced_by(builder.class) {
            Some(Refused::NotProduced)
        } else if !fits(tile.0) || !fits(tile.1) {
            Some(Refused::OffGrid)
        } else if class != crate::units::FARM
            && !self.affordable(player, &self.price(player, class, tech))
        {
            Some(Refused::Unaffordable)
        } else {
            None
        };
        assert!(builder.owner == player, "the sender's own unit");
        assert!(refused != Some(Refused::Unknown), "the rules hold the class and its tech");
        refused
    }

    /// Why `player`'s order for `building` to train `class` would be ignored.
    pub fn train_refusal(&self, player: u8, building: u32, class: u16) -> Option<Refused> {
        let Some(index) = self.owned(player, building) else { return Some(Refused::NotOwned) };
        let Some(kind) = self.rules.classes.get(usize::from(class)).filter(|c| c.present) else {
            return Some(Refused::Unknown);
        };
        let Some(tech) = crate::techs::find(self.rules.techs, kind.tech_id) else {
            return Some(Refused::Unknown);
        };
        if !self.available(player, tech) {
            return Some(Refused::Unavailable);
        }
        let producer = self.units[crate::map::index(index)];
        let refused = if tech.object != i32::from(class) || !tech.produced_by(producer.class) {
            Some(Refused::NotProduced)
        } else if kind.unit_kind == LIMITED_UNIT_KIND && self.limited_units_full(player, true, true)
        {
            Some(Refused::LimitedFull)
        } else if !self
            .affordable(player, &self.price_at(player, class, tech, Some(producer.class)))
        {
            Some(Refused::Unaffordable)
        } else {
            None
        };
        assert!(producer.owner == player, "the sender's own building");
        assert!(refused != Some(Refused::Unknown), "the rules hold the class and its tech");
        refused
    }

    /// Why `player`'s order for `building` to research `tech_id` would be ignored.
    pub fn research_refusal(&self, player: u8, building: u32, tech_id: i32) -> Option<Refused> {
        let Some(index) = self.owned(player, building) else { return Some(Refused::NotOwned) };
        let Ok(position) = self.rules.techs.binary_search_by_key(&tech_id, |t| t.id) else {
            return Some(Refused::Unknown);
        };
        let tech = self.rules.techs[position];
        let position = u16::try_from(position).expect("under TECH_COUNT_MAX");
        let producer = self.units[crate::map::index(index)];
        let refused = if tech.object >= 0 || !tech.produced_by(producer.class) {
            Some(Refused::NotProduced)
        } else if self.researched(player, position) {
            Some(Refused::Researched)
        } else if !self.available(player, &tech) {
            Some(Refused::Unavailable)
        } else if self.research_queued(player, position) {
            Some(Refused::Queued)
        } else if !self
            .affordable(player, &self.research_price_at(player, &tech, Some(producer.class)))
        {
            Some(Refused::Unaffordable)
        } else {
            None
        };
        assert!(producer.owner == player, "the sender's own building");
        assert_eq!(self.rules.techs[usize::from(position)].id, tech_id, "the tech named");
        refused
    }

    /// Why `player`'s order for `unit` to board `transport` would be ignored.
    pub fn load_refusal(&self, player: u8, unit: u32, transport: u32) -> Option<Refused> {
        let Some(index) = self.owned(player, unit) else { return Some(Refused::NotOwned) };
        let Some(host) = self.owned(player, transport) else { return Some(Refused::NotOwned) };
        let refused = if index == host {
            Some(Refused::Itself)
        } else if !self.can_carry(host, index) {
            Some(Refused::CannotCarry)
        } else {
            None
        };
        assert!(self.units[crate::map::index(index)].owner == player, "the sender's own");
        assert!(self.units[crate::map::index(host)].owner == player, "the sender's own");
        refused
    }

    /// Whether `player` can pay `costs`: [`World::pay`]'s test, nothing taken.
    fn affordable(&self, player: u8, costs: &[i32; STOCKPILE_SLOTS]) -> bool {
        let costs = self.adjusted(player, costs);
        let stockpile = &self.players[usize::from(player)].stockpile;
        let affordable = stockpile.iter().zip(&costs).all(|(have, cost)| have >= cost);
        assert!(self.players[usize::from(player)].present, "only players in the game pay");
        affordable
    }
}

#[cfg(test)]
mod tests {
    use crate::command::{Action, Command};
    use crate::refusals::Refused;
    use crate::world::tests::Fixture;
    extern crate std;

    /// A Build's refusal is `None` exactly when the order lays a foundation: the fixture's
    /// citizen (class 2) and town center (class 4, 10 wood) on a flat map, tried with too
    /// little wood, by a unit that is not the player's, off the map, and then as it is laid.
    #[test]
    fn a_build_refusal_matches_the_order() {
        let prepare = |fixture: &mut Fixture| fixture.players = 3;
        crate::behavior::citizens::tests::with_fixture(prepare, build_refusals);
    }

    /// [`a_build_refusal_matches_the_order`] on a world whose citizens run the script.
    fn build_refusals(world: &mut crate::world::World<'_>) {
        let citizen = world.spawn(1, 2, 4.5, 4.5, None).unwrap();
        let other = world.spawn(2, 2, 8.5, 8.5, None).unwrap();
        let tries = [(citizen, (5, 5), 9), (other, (5, 5), 10), (citizen, (40, 40), 10)];
        let tries = tries.into_iter().chain([(citizen, (5, 5), 10)]);
        let mut refusals = std::vec::Vec::new();
        for (tick, (unit, tile, wood)) in (0u32..).zip(tries) {
            world.set_stockpile(1, [0, 0, 0, wood, 0, 0, 0]);
            let refusal = world.build_refusal(1, unit, (4, tile));
            let before = world.units().iter().filter(|u| u.class == 4).count();
            let action = Action::Build { unit, class: 4, tile };
            world.submit(Command { tick, player: 1, sequence: tick, action }).unwrap();
            world.step();
            let laid = world.units().iter().filter(|u| u.class == 4).count() > before;
            assert_eq!(laid, refusal.is_none(), "{tile:?}: laid exactly when not refused");
            refusals.push(refusal);
        }
        assert_eq!(refusals[0], Some(Refused::Unaffordable), "nine wood of ten");
        assert_eq!(refusals[1], Some(Refused::NotOwned), "another player's citizen");
        assert!(matches!(refusals[2], Some(Refused::Unplaceable(_))), "off the map");
        assert_eq!(refusals[3], None, "laid");
    }

    /// A Train's refusal is `None` exactly when the order queues: the fixture's town center
    /// trains no fighter it does not produce, and a citizen class that is no producer is
    /// refused as not produced.
    #[test]
    fn a_train_refusal_names_the_test_that_fails() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(5);
        let citizen = world.spawn(1, 2, 4.5, 4.5, None).unwrap();
        assert_eq!(world.train_refusal(1, citizen + 99, 2), Some(Refused::NotOwned));
        assert_eq!(world.train_refusal(1, citizen, 999), Some(Refused::Unknown));
        let refusal = world.train_refusal(1, citizen, 2);
        assert!(refusal.is_some(), "a citizen trains nothing: {refusal:?}");
        let before = world.units().iter().find(|u| u.id == citizen).unwrap().queue_length;
        let action = Action::Train { building: citizen, class: 2 };
        world.submit(Command { tick: 0, player: 1, sequence: 0, action }).unwrap();
        world.step();
        let after = world.units().iter().find(|u| u.id == citizen).unwrap().queue_length;
        assert_eq!(before, after, "the refused order queued nothing");
    }
}
