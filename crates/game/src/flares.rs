//! The flare a player sends to a map point (`EEMSendFlare`, message 0x9c; `notes/interface.md`
//! 7.4) and the unit portrait's cancel of the items in production (`EEMRemoveTechnology` with
//! its current flag).
//!
//! `EEMSendFlare::Execute` (004bd6db) raises a minimap flare, a player event of kind 3
//! (`MinimapFlare_0055eda6`), at the tile for the sender, then for each player on the sender's
//! ally list (`player+0x884`), calling each one's slot 38 with the sender and the tile: nothing
//! for a human player (`EEPlayer` 00474e82 returns at once), and for a computer player still in
//! the game its combat manager's `RespondToAttack` (`EECPCombatManager::virtual_1` 0047111d,
//! from 0043d724 with five flags set; `computer::respond`, answered at the computer players' next
//! step). Each flare is listed in the player's events (`crate::player_events`, kind 3, the
//! sender's first), which count toward the fifteen their trim keeps; for the view the world
//! also keeps the last few flares, with their tick and recipients, and neither saves nor hashes
//! those. The allies are walked in the order of the sender's list ([`World::allies_of`]).

use crate::units::Item;
use crate::world::{PLAYER_COUNT_MAX, World};

/// The flares kept for the view: more than a frame's worth of commands can send.
pub const FLARES_MAX: usize = 16;

/// A flare sent: the tick it was applied on, its sender, the tile, and a bit per player who
/// sees it (the sender and its allies).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Flare {
    pub tick: u32,
    pub sender: u8,
    pub tile: (u16, u16),
    pub recipients: u32,
}

/// The last [`FLARES_MAX`] flares, oldest overwritten first.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Flares {
    flares: [Flare; FLARES_MAX],
    count: u32,
}

impl Flares {
    /// The flares kept, oldest first.
    pub fn iter(&self) -> impl Iterator<Item = &Flare> {
        let kept = usize::try_from(self.count).unwrap_or(FLARES_MAX).min(FLARES_MAX);
        let start = usize::try_from(self.count).unwrap_or(0) % FLARES_MAX;
        let first = if kept < FLARES_MAX { 0 } else { start };
        assert!(kept <= FLARES_MAX, "a bounded ring");
        (0..kept).map(move |i| &self.flares[(first + i) % FLARES_MAX])
    }

    fn push(&mut self, flare: Flare) {
        let at = usize::try_from(self.count).unwrap_or(0) % FLARES_MAX;
        self.flares[at] = flare;
        self.count = self.count.wrapping_add(1);
        assert_eq!(self.flares[at], flare, "kept");
        assert!(self.iter().count() <= FLARES_MAX, "a bounded ring");
    }
}

impl World<'_> {
    /// The flares sent lately, oldest first, for the view.
    pub fn flares(&self) -> impl Iterator<Item = &Flare> {
        assert!(self.flares.iter().count() <= FLARES_MAX, "a bounded ring");
        self.flares.iter()
    }

    /// Player `player` sends a flare to `tile` (`EEMSendFlare::Execute` 004bd6db): the sender
    /// and each ally see it, one out of the game too. A tile off the map is refused (the minimap and the world
    /// click send only tiles on it, `MapGetTileAtPoint_0040dd00`).
    pub(crate) fn order_flare(&mut self, player: u8, tile: (u16, u16)) {
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a sender in a slot");
        let side = self.map.side();
        if u32::from(tile.0) >= side || u32::from(tile.1) >= side {
            return;
        }
        let mut allies = [0u8; PLAYER_COUNT_MAX];
        let count = self.allies_of(player, &mut allies);
        let recipients = allies[..count].iter().fold(1u32 << player, |r, ally| r | 1 << ally);
        let tick = self.tick();
        self.flares.push(Flare { tick, sender: player, tile, recipients });
        let at = (i32::from(tile.0), i32::from(tile.1));
        self.raise_flare_event(player, at);
        // Each ally's flare, then its slot 38: a computer player's combat manager answers
        // (0043d724).
        for ally in allies[..count].iter().copied() {
            self.raise_flare_event(ally, at);
            let _ = self.post_flare_answer(ally, player, tile);
        }
        assert!(recipients & 1 << player != 0, "the sender sees its own flare");
        assert!(recipients >> PLAYER_COUNT_MAX == 0, "a bit per slot");
    }

    /// A trigger's flare for `player` at `tile` (player effect 11, `EESMEffect::Execute`
    /// 005aea13): listed with its events (`MinimapFlare_0055eda6`, kind 3, no string, no
    /// search), and kept for the view as a flare only `player` sees. Nobody answers it.
    pub(crate) fn raise_trigger_flare(&mut self, player: u8, tile: (u32, u32)) {
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player slot");
        let side = self.map.side();
        assert!(tile.0 < side && tile.1 < side, "on the map");
        let (Ok(x), Ok(y)) = (u16::try_from(tile.0), u16::try_from(tile.1)) else { return };
        let tick = self.tick();
        self.flares.push(Flare { tick, sender: player, tile: (x, y), recipients: 1 << player });
        self.raise_flare_event(player, (i32::from(x), i32::from(y)));
    }

    /// Player `player` cancels the items in production of its selected producers like
    /// `building` (`EEMRemoveTechnology::Execute` 004bbbb1 with its current flag): the named
    /// unit must live (any owner's, as read); then each unit of the sender's selection that
    /// lives and is of the same class cancels its current item (`CancelCurrentProduction`
    /// 005ef6a7): the price back in full through the player's cost hook, the item gone, the
    /// timer cleared. An item not yet started (the port's head with no time running) is not in
    /// production, and stays.
    pub(crate) fn order_cancel_production(&mut self, player: u8, building: u32) {
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a sender in a slot");
        let Some(named) = self.index_of(building) else { return };
        let named = self.units[crate::map::index(named)];
        if !named.alive || named.hit_points == 0 {
            return;
        }
        let bit = 1u32 << player;
        let mut cancelled = 0u32;
        for index in 0..self.unit_count {
            let unit = self.units[crate::map::index(index)];
            let selected = unit.selected & bit != 0 && unit.alive && unit.hit_points > 0;
            if selected && unit.class == named.class && self.cancel_current(index) {
                cancelled += 1;
            }
        }
        assert!(cancelled <= self.unit_count, "at most one cancel a unit");
        assert!(named.alive, "a living unit names the class");
    }

    /// Cancels the item unit `index` has in production (`CancelCurrentProduction` 005ef6a7),
    /// refunding its owner at the building's own price (slot 17 with its object); false when nothing is in production.
    fn cancel_current(&mut self, index: u32) -> bool {
        let unit = self.units[crate::map::index(index)];
        if unit.production_milliseconds <= 0 || unit.queue_length == 0 {
            return false;
        }
        let owner = unit.owner;
        let price = match self.queue(&unit).first().copied() {
            Some(Item::Unit(class)) => {
                let tech_id = self.kind(owner, class).tech_id;
                let Some(tech) = crate::techs::find(self.rules.techs, tech_id) else {
                    return false;
                };
                self.price_at(owner, class, tech, Some(unit.class))
            }
            Some(Item::Research(at)) => {
                let Some(tech) = self.rules.techs.get(usize::from(at)).copied() else {
                    return false;
                };
                self.research_price_at(owner, &tech, Some(unit.class))
            }
            Some(Item::Empty) | None => return false,
        };
        // Each amount passes the player's cost hook, as paying did (slot 17 with 1.0).
        let price = self.adjusted(owner, &price);
        let length = unit.queue_length;
        self.queue_remove(index, 0);
        self.units[crate::map::index(index)].production_milliseconds = 0;
        self.give_back(owner, &price);
        assert_eq!(self.units[crate::map::index(index)].queue_length, length - 1, "one fewer");
        true
    }
}

#[cfg(test)]
mod tests {
    use crate::command::{Action, Command};
    use crate::world::tests::Fixture;

    /// A flare reaches its sender and the players at peace with it both ways, not an enemy;
    /// a tile off the map sends nothing (`EEMSendFlare::Execute` 004bd6db, the ally list).
    #[test]
    fn a_flare_reaches_the_sender_and_its_allies() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(5);
        world.set_war(1, 2, true);
        world.set_war(2, 1, true);
        let order = |tick, action| Command { tick, player: 1, sequence: tick, action };
        world.submit(order(0, Action::Flare { tile: (3, 4) })).unwrap();
        world.submit(order(1, Action::Flare { tile: (999, 4) })).unwrap();
        world.step();
        world.step();
        assert_eq!(world.flares().count(), 1, "the tile off the map is refused");
        let sent = *world.flares().next().unwrap();
        assert_eq!((sent.tick, sent.sender, sent.tile), (0, 1, (3, 4)));
        assert_eq!(sent.recipients & 0b110, 0b010, "the sender, not its enemy");
    }

    /// The ring keeps the last sixteen flares, oldest first.
    #[test]
    fn the_flares_kept_are_the_newest() {
        let mut flares = super::Flares::default();
        for tick in 0..20 {
            flares.push(super::Flare { tick, sender: 1, tile: (0, 0), recipients: 2 });
        }
        assert_eq!(flares.iter().count(), 16, "sixteen kept");
        assert!(flares.iter().map(|f| f.tick).eq(4..20), "the newest, oldest first");
    }

    /// A town center trains two citizens; the portrait's cancel takes the one in production
    /// (not the queued one behind it) and refunds it in full, for each selected producer of
    /// the class, and does nothing to an unselected one
    /// (`CancelCurrentProduction` 005ef6a7 from `EEMRemoveTechnology` with its current flag).
    #[test]
    fn the_portrait_cancels_the_item_in_production() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(5);
        world.set_stockpile(1, [0, 0, 50, 0, 0, 0, 0]);
        let hall = world.spawn(1, 4, 5.5, 5.5, None).unwrap();
        let other = world.spawn(1, 4, 6.5, 8.5, None).unwrap();
        let order = |tick, action| Command { tick, player: 1, sequence: tick, action };
        world.submit(order(0, Action::Train { building: hall, class: 2 })).unwrap();
        world.submit(order(1, Action::Train { building: hall, class: 2 })).unwrap();
        world.submit(order(2, Action::Train { building: other, class: 2 })).unwrap();
        world.submit(order(3, Action::Select { unit: hall })).unwrap();
        for _ in 0..4 {
            world.step();
        }
        assert_eq!(world.player(1).unwrap().stockpile[2], 20, "three paid for");
        assert!(world.unit(hall).unwrap().production_milliseconds > 0, "the head started");
        world.submit(order(4, Action::CancelProduction { building: other })).unwrap();
        world.step();
        assert_eq!(world.player(1).unwrap().stockpile[2], 30, "the selected one's head back");
        assert_eq!(world.unit(hall).unwrap().queue_length, 1, "the queued one stays");
        assert_eq!(world.unit(other).unwrap().queue_length, 1, "the unselected one keeps its own");
        // The queued item behind starts in the same tick; a second cancel takes it.
        world.submit(order(5, Action::CancelProduction { building: hall })).unwrap();
        world.step();
        assert_eq!(world.player(1).unwrap().stockpile[2], 40, "the next one back too");
        assert_eq!(world.unit(hall).unwrap().queue_length, 0, "nothing left");
    }
}
