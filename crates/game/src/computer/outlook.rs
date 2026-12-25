//! What a computer player plans its economy against, read for reports and never by the
//! simulation: the population target, the citizens it wants and has, and what keeps the unit
//! manager from asking for more (`Update_00490ad6`, `notes/computer_players.md` 3.4.1, 3.7).

use super::Computers;
use crate::techs::EPOCH_COUNT;
use crate::units::Item;
use crate::world::World;

/// A computer player's economy at one moment.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Outlook {
    /// The population it trains against (slot 31, 004311b9), as the 60 s timer last set it.
    pub cap: u32,
    /// The target worked out now (`ComputePopulationTarget` 0042f7a5).
    pub target: u32,
    /// The population it uses.
    pub population: i32,
    /// The citizens wanted (`GetWantedCitizenCount` 0048eddb), and those it counts: both
    /// citizens and the epoch's fishing boats (`FUN_0048f819`).
    pub wanted: u32,
    pub citizens: u32,
    /// The units in training by its own count (`+0x13c`), and by its producers' queues.
    pub in_training: i32,
    pub queued: u32,
    /// The citizens in its request lists and in its producers' queues.
    pub citizens_asked: u32,
    pub citizens_queued: u32,
    /// Requests for units and for buildings, and the units the first ask for.
    pub unit_requests: u32,
    pub units_asked: u32,
    pub building_requests: u32,
    /// Whether activity 3 (training citizens) is on.
    pub training_on: bool,
    /// The Settlement held to become a Town Center (`+0x50`), by id; the citizens its garrison
    /// counts, the room it has in all and its action; and when the next is looked for.
    pub settlement_held: Option<u32>,
    pub settlement_garrison: (u32, u32, u16),
    pub settlement_ms: u32,
    /// The gatherers wanted by resource (`+0x150`).
    pub gatherers: [u32; crate::world::STOCKPILE_SLOTS],
    /// The citizens and boats its lists hold (`+0xa4`): nobody's first, then by resource; and
    /// its living citizens that stand idle.
    pub listed: [u32; super::gatherers::LISTS as usize],
    pub idle: u32,
    /// Its resource centers, and for stone, gold and iron the centers that list a site with
    /// something left and those whose site its citizens may take now (`FindMineralSite`
    /// 0048c204).
    pub centers: u32,
    pub minerals: [(u32, u32); 3],
    /// The buildings its requests ask for, the first of them.
    pub buildings: [u16; 8],
}

impl Computers<'_> {
    /// `player`'s economy now; `None` for a player no started computer plays.
    pub fn outlook(&self, world: &World<'_>, player: u8) -> Option<Outlook> {
        let computer = world.computer_state.players.get(usize::from(player))?.as_ref()?;
        let epoch = world.player(player)?.epoch.min(EPOCH_COUNT - 1);
        let cap = u32::try_from(Self::training_cap(world, player)).expect("a cap");
        let units = computer.requests[..usize::from(computer.request_count)].iter();
        let citizen = |class: u16| {
            class == self.roster.citizen
                || class == crate::units::CITIZEN
                || class == crate::units::FEMALE_CITIZEN
        };
        let mut outlook = Outlook {
            cap,
            target: self.population_target(world, player).unwrap_or(cap),
            population: world.population_used(player),
            wanted: self.wanted_citizens(world, player),
            citizens: self.citizens_and_boats(world, player, epoch),
            in_training: computer.in_training,
            training_on: Self::on(computer, 3),
            gatherers: computer.targets,
            settlement_held: computer.upgrades.town,
            settlement_ms: computer.upgrades.town_ms,
            ..Outlook::default()
        };
        self.count_gatherers(world, player, &mut outlook);
        if let Some(held) = computer.upgrades.town.and_then(|id| world.unit(id)) {
            let room = world.kind(player, held.class).garrison_capacity;
            outlook.settlement_garrison = (held.garrison, room, held.action);
        }
        for request in units {
            if request.building {
                let at = usize::try_from(outlook.building_requests).unwrap_or(usize::MAX);
                if let Some(slot) = outlook.buildings.get_mut(at) {
                    *slot = request.class;
                }
                outlook.building_requests += 1;
                continue;
            }
            outlook.unit_requests += 1;
            outlook.units_asked += u32::from(request.count);
            if citizen(request.class) {
                outlook.citizens_asked += u32::from(request.count);
            }
        }
        for unit in world.owned_living(player) {
            for item in world.queue(unit) {
                if let Item::Unit(class) = item {
                    outlook.queued += 1;
                    outlook.citizens_queued += u32::from(citizen(*class));
                }
            }
        }
        assert!(outlook.citizens_asked <= outlook.units_asked, "citizens are units");
        assert!(outlook.citizens_queued <= outlook.queued, "citizens are units");
        Some(outlook)
    }

    /// The gatherer lists and the mineral sites of `player`'s centers.
    fn count_gatherers(&self, world: &World<'_>, player: u8, outlook: &mut Outlook) {
        let lists = &world.gatherers[usize::from(player)];
        for (list, count) in (0u8..).zip(outlook.listed.iter_mut()) {
            *count = lists.len(list);
        }
        let idle = crate::behavior::action::IDLE;
        let citizens = self.filed_citizens(world, player);
        let idle = citizens.filter(|u| u.alive && !u.held && u.action == idle).count();
        outlook.idle = u32::try_from(idle).expect("units of the table");
        let centers = &world.centers[usize::from(player)];
        outlook.centers = u32::from(centers.count);
        for (kind, (with, open)) in (4i32..).zip(outlook.minerals.iter_mut()) {
            for center in &centers.centers[..usize::from(centers.count)] {
                let site = center.resource(world, kind).and_then(|id| world.unit(id));
                *with += u32::from(site.is_some());
                let usable = site.is_some_and(|s| self.site_usable(world, player, s));
                *open += u32::from(center.enabled && usable);
            }
        }
        assert!(outlook.minerals.iter().all(|(with, open)| open <= with), "a site to open");
        assert!(player != 0, "the world gathers nothing");
    }
}
