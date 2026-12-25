//! The computer players' economy (`EECPCivilizationManager`, `notes/computer_players.md` 3).

use super::{Computer, Computers, REQUESTS_MAX, Request};
use crate::world::{STOCKPILE_SLOTS, World};

/// The plan's two lists of activities, by war state (`ComputeActivityPlan` 0042f912, read in
/// the disassembly: the pushes go to `ebp-0x10` or `ebp-0x2c`): the first in order, the second
/// shuffled and appended to it when both hold an activity.
const FIRST: [[u8; 6]; 3] = [[3, 1, 0, 6, 4, 7], [0, 2, 1, 3, 4, 9], [8, 6, 4, 3, 1, 9]];
const SECOND: [[u8; 3]; 3] = [[9, 2, 8], [6, 7, 8], [2, 0, 7]];
/// Stockpile slots: food, wood, stone, gold, iron.
/// The activities with a flag: 0 to 9 but 5.
const EVERY_ACTIVITY: u16 = 0b11_1101_1111;
const FOOD: usize = 2;
const WOOD: usize = 3;
const STONE: usize = 4;
const GOLD: usize = 5;
const IRON: usize = 6;

impl Computers<'_> {
    /// The plan (`ComputeActivityPlan` 0042f912): which activities run until the next plan. The
    /// activities whose thresholds hold are listed in two lists by the war state; when both
    /// hold one, the second is shuffled (`random_shuffle` 00440311, one draw per element past
    /// the first) and appended to the first, and the first attribute 66 + 1 of the first list
    /// run. With the first list empty, nothing runs. With unlimited resources (`IsGameTypeFive`
    /// 00431156) every activity runs, whatever the stockpile, with no draw.
    pub(super) fn plan(&self, computer: &mut Computer, world: &mut World<'_>, now: u32) {
        if self.unlimited {
            computer.activities = EVERY_ACTIVITY;
            return;
        }
        let stock = world.player(computer.player).expect("a computer player plays").stockpile;
        let first = |id: usize| self.attributes[id].first;
        let at_least = |slot: usize, id: usize| stock[slot] >= first(id);
        // The times left, 0 once passed, against the windows in milliseconds (`imul 1000`).
        #[allow(clippy::cast_sign_loss, reason = "the original's unsigned compare")]
        let window = |id: usize| first(id).wrapping_mul(1000) as u32;
        let attack_far = computer.attack_ms.saturating_sub(now) > window(65);
        let epoch_near = computer.epoch_ms.saturating_sub(now) < window(64);
        let holds = |activity: u8| match activity {
            0 => attack_far && epoch_near,
            1 => at_least(WOOD, 56),
            2 => at_least(GOLD, 57),
            3 => at_least(FOOD, 58) && attack_far,
            // Both against attribute 59 (0043f66f's entry 4 compares with `+0xe40`, as 9's does;
            // 60 is activity 5's, which no plan lists).
            4 => at_least(WOOD, 59) && at_least(STONE, 59),
            // Or a building or citizen was hit since the war last cooled down (`+0xef8`,
            // `+0xef7`, set by the hit hook 0043163c).
            6 => {
                (at_least(FOOD, 61) && at_least(GOLD, 61) && at_least(IRON, 61))
                    || computer.hit_building
                    || computer.hit_citizen
            }
            7 => at_least(FOOD, 62) && at_least(GOLD, 62) && at_least(IRON, 62),
            8 => at_least(GOLD, 63),
            9 => at_least(WOOD, 59),
            _ => false,
        };
        let enabled = usize::try_from(first(66).max(0)).unwrap_or(4) + 1;
        assert!(enabled >= 1, "at least one activity runs");
        // The war state (`+0xa28`, `crate::war`).
        let state = usize::from(world.war(computer.player).state);
        let mut list = [0u8; 9];
        let mut count = 0usize;
        for activity in FIRST[state].iter().copied().filter(|a| holds(*a)) {
            list[count] = activity;
            count += 1;
        }
        let mut second = [0u8; 3];
        let mut seconds = 0usize;
        for activity in SECOND[state].iter().copied().filter(|a| holds(*a)) {
            second[seconds] = activity;
            seconds += 1;
        }
        if count > 0 && seconds > 0 {
            super::selector::shuffle(world, &mut second[..seconds]);
            list[count..count + seconds].copy_from_slice(&second[..seconds]);
            count += seconds;
        }
        computer.activities = 0;
        for activity in list[..count].iter().take(enabled) {
            computer.activities |= 1 << activity;
        }
        assert!(computer.activities.count_ones() as usize <= enabled);
        assert!(computer.activities >> 10 == 0, "nine activities, 0 to 9");
    }

    pub(super) fn on(computer: &Computer, activity: u8) -> bool {
        assert!(activity < 10);
        assert!(activity != 5, "activity 5 has no flag");
        computer.activities >> activity & 1 == 1
    }

    /// The unit manager's citizens (`CollectCitizens` 0048f725): its record of Female Citizens
    /// (0x1e0), then of Citizens (0x20), each in its filing order (`computer::records`): the
    /// Citizens go into the emptied list, then the Female Citizens before them, both inserts
    /// at the list's begin (0048f767 and 0048f7ae, `VectorBegin_005b9d91`) **[sure]**. A
    /// roster citizen of another class (the tests' fixtures) comes first **[port]**.
    pub(super) fn filed_citizens<'w>(
        &self,
        world: &'w World<'_>,
        player: u8,
    ) -> impl Iterator<Item = &'w crate::units::Unit> + 'w {
        use crate::units::{CITIZEN, FEMALE_CITIZEN};
        let roster = self.roster.citizen;
        let other = (roster != CITIZEN && roster != FEMALE_CITIZEN).then_some(roster);
        assert!(player != 0, "the world has no citizens");
        assert!(roster != self.roster.town_center, "two classes");
        let classes = other.into_iter().chain([FEMALE_CITIZEN, CITIZEN]);
        classes.flat_map(move |class| world.record(player, class)).filter_map(|id| world.unit(id))
    }

    /// Whether `unit` is one of the citizens the unit manager counts (`GetWantedCitizenCount`
    /// 0048eddb): a Citizen or a Female Citizen, which a citizen in training becomes half the
    /// time (`notes/economy.md` 4.2).
    pub(super) fn citizen(&self, unit: &crate::units::Unit) -> bool {
        let citizen = unit.class == self.roster.citizen
            || unit.class == crate::units::CITIZEN
            || unit.class == crate::units::FEMALE_CITIZEN;
        assert!(!citizen || unit.class != self.roster.town_center, "never the town center");
        assert!(usize::from(unit.class) < usize::from(u16::MAX), "a class");
        citizen
    }

    /// The player's living citizens of both kinds.
    fn citizens(&self, world: &World<'_>, player: u8) -> u32 {
        let count = world.owned_living(player).filter(|u| self.citizen(u)).count();
        let count = u32::try_from(count).expect("bounded");
        assert!(count <= crate::units::UNIT_COUNT_MAX, "units of the table");
        assert!(player != 0, "the world has no citizens");
        count
    }

    /// The units the gatherer targets share (`ComputeGathererTargets_0048d0a2`): those in
    /// lists 0 and 2 to 6, the sunk boats and the citizens converted away among them.
    fn listed(computer: &Computer, world: &World<'_>) -> u32 {
        let p = usize::from(computer.player);
        let lists = &world.gatherers[p];
        let listed = lists.len(0) + (2..super::gatherers::LISTS).map(|l| lists.len(l)).sum::<u32>();
        assert!(listed <= super::gatherers::LISTED_LIMIT, "bounded");
        assert!(computer.player != 0, "the world gathers nothing");
        listed
    }

    /// The economy, each think (`EECPCivilizationManager::Update` 0046e2c7).
    pub(super) fn economy(&self, computer: &mut Computer, world: &mut World<'_>, now: u32) {
        if !computer.updated {
            self.first_update(computer, world);
            // The constructor's `+0x79`: the first update times the first epoch.
            computer.epoch_ms = self.epoch_delay(computer, world, now);
            // The resource manager's first update arms its timers (`Update_0048d263`, `+0x187`):
            // the targets 5 s on (`+0x174`), the assignment 10 s on (`+0x178`).
            computer.gather_targets_ms = now + 5000;
            computer.assign_ms = now + 10_000;
            // And makes its lists (`+0x187`, `computer::gatherers`).
            self.gatherers_first(computer, world, now);
        } else if !world.gatherers[usize::from(computer.player)].built {
            // An original saved game's resource manager, whose repair cleared `+0x187`
            // (`FUN_0048c977`), lists its sites and arms its timers again at its first update
            // (`Update_0048d263`), over the lists the load kept (`computer::loaded`).
            self.gatherers_relisted(computer, world, now);
            (computer.gather_targets_ms, computer.assign_ms) = (now + 5000, now + 10_000);
        } else if !world.gatherers[usize::from(computer.player)].forests.listed {
            // A loaded game's first update makes the forest list again (`RestoreAfterLoad`
            // 0048c977 clears `+0x187`): its forests are numbered afresh.
            let base =
                super::expansion::on_map(world, super::gatherers::base_point(world, computer));
            let mut forests = world.gatherers[usize::from(computer.player)].forests;
            forests.list(world, base.map(|_| super::gatherers::base_point(world, computer)));
            world.gatherers[usize::from(computer.player)].forests = forests;
        }
        self.new_epoch(computer, world, now);
        let citizens = self.citizens(world, computer.player);
        // The unit manager first: citizens asked for and requests trained within the
        // population room (`Update_00490ad6`, `computer::training`).
        self.unit_manager(computer, world);
        // A trigger can stop the gathering and building (the Gather and Build toggles). The
        // resource manager's timers run only with the Gather toggle (`+0xeff`), and a timer at
        // 0 is only armed (`Update_0048d263`).
        let gathering = world.ai_toggle(computer.player, crate::world::AI_GATHER);
        let building = world.ai_toggle(computer.player, crate::world::AI_BUILD);
        if gathering && now >= computer.gather_targets_ms {
            if computer.gather_targets_ms != 0 {
                let listed = Self::listed(computer, world);
                // What this think's refunds and losses did to the demand is in it already.
                super::demand::settle(computer, world);
                self.gather_targets(computer, world, listed);
            }
            computer.gather_targets_ms = now + 5000;
        }
        assert!(world.player(computer.player).is_some(), "a player in the game");
        assert!(computer.player != 0, "the world has no economy");
        if gathering && now >= computer.assign_ms {
            if computer.assign_ms != 0 {
                self.assign_gatherers(computer, world, now);
            }
            computer.assign_ms = now + 10_000;
        }
        if gathering {
            self.return_idle(computer, world, now);
        }
        // The build manager, every 3 s once its timer has strictly passed (`Update` 00468540).
        if building && computer.build_ms < now {
            self.build(computer, world);
            // Every 120 s once its timer has strictly passed, but not at the first expiry,
            // which only arms it (`+0x140`).
            if computer.tend_ms < now {
                if computer.tend_ms != 0 {
                    self.tend_sites(computer, world);
                }
                computer.tend_ms = now + 120_000;
            }
            computer.build_ms = now + 3000;
        }
        // The research and the wall managers, before the epoch is looked at.
        self.research(computer, world, now);
        self.walls(computer, world, now);
        self.epoch(computer, world, now);
        self.counts(computer, world, now);
        // With the Build/Repair toggle, the repair pass every 31 s; its timer starts at 0, so
        // the first think repairs (`Update` 0046e2c7).
        if building && now >= computer.repair_ms {
            self.repair(computer, world);
            computer.repair_ms = now + 31_000;
        }
        // The town center and capitol upgrades, on their minute timers (`computer::upgrades`).
        self.upgrades(computer, world, now);
        // Houses every 59 s with activity 9, but not at the first expiry (`+0x6c`).
        if Self::on(computer, 9) && computer.houses_ms <= now {
            if computer.houses_ms != 0 {
                self.queue_houses(computer, world);
            }
            computer.houses_ms = now + 59_000;
        }
        assert!(
            computer.targets[0] == 0 && computer.targets[1] == 0,
            "no gatherers for slots 0 and 1"
        );
        assert!(usize::from(computer.request_count) <= REQUESTS_MAX);
        assert!(citizens <= crate::units::UNIT_COUNT_MAX, "units of the table");
    }

    /// The building counts' timing (`Update` 0046e2c7, `+0x74` and `+0x5c`): the counts run at
    /// a think more than 30 s after the think that followed their last run.
    fn counts(&self, computer: &mut Computer, world: &World<'_>, now: u32) {
        if computer.counted {
            computer.counted = false;
            computer.counts_ms = now;
        } else if computer.counts_ms == 0 || now.wrapping_sub(computer.counts_ms) > 30_000 {
            computer.counted = self.check_building_counts(computer, world);
        }
        assert!(computer.counts_ms <= now, "a time passed");
        assert!(usize::from(computer.request_count) <= REQUESTS_MAX, "a bounded list");
    }

    /// The next epoch's timing, at the top of the civilization manager's update: with its mark
    /// (`+0x79`) set, the update times the next epoch (`SetNextEpochAdvanceTime` 0046de8c) and
    /// clears it. The research manager's hook sets it as an epoch is researched
    /// (`World::epoch_researched`), and the research start for an epoch whose producers' records
    /// are empty (`StartQueuedResearch` 004865d3).
    fn new_epoch(&self, computer: &mut Computer, world: &mut World<'_>, now: u32) {
        if computer.retime {
            computer.retime = false;
            computer.epoch_ms = self.epoch_delay(computer, world, now);
        }
        assert!(!computer.retime, "timed");
        assert!(computer.player != 0, "the world advances nowhere");
    }

    /// The epoch, each think (`Update` 0046e2c7): with no advance under way and something
    /// wanted from a later epoch, or a human player ahead, an advance is attempted. An advance
    /// (`+0x78`) ends when the epoch is researched, when its producer's record is found empty
    /// (`StartQueuedResearch` 004865d3) or when the building producing it is lost
    /// (`World::note_lost_producer`), and at nothing else.
    fn epoch(&self, computer: &mut Computer, world: &mut World<'_>, now: u32) {
        let player = computer.player;
        let epoch = world.player(player).map_or(0, |p| p.epoch);
        if !computer.advancing && Self::wants_next_epoch(computer, world) {
            self.attempt_epoch_advance(computer, world, now);
        }
        assert!(epoch < crate::techs::EPOCH_COUNT, "an epoch");
        assert!(!computer.advancing || !computer.waiting, "waiting ends before the advance");
    }

    /// The resource manager's demand (`+0x134`, `computer::demand`) by stockpile slot, as the
    /// attack choice's claim reads it.
    pub(super) fn demand(&self, computer: &Computer, world: &World<'_>) -> [i64; STOCKPILE_SLOTS] {
        let mut demand = [0i64; STOCKPILE_SLOTS];
        for (slot, word) in demand[FOOD..].iter_mut().zip(computer.demand) {
            *slot = i64::from(word);
        }
        assert_eq!(demand[0] + demand[1], 0, "slots 0 and 1 hold no resource");
        assert!(computer.player != 0 && world.player(computer.player).is_some(), "a player");
        demand
    }

    /// Splits the citizens among the resources by outstanding demand
    /// (`ComputeGathererTargets_0048d0a2`, read in the decompilation and disassembly): the
    /// least of the five demands (from 100000, `<=`) is taken from every demand not zero when
    /// it is below zero; then, with citizens and some demand, each resource from food to iron
    /// in turn: a negative demand wants none; otherwise its share of the citizens,
    /// `demand / total × citizens` on the x87 (`fild`, `fidiv`, `fimul`), stored as `f32` and
    /// rounded to nearest (`fistp`). Stone, gold and iron are held to six gatherers a site
    /// (`dbworld` row 22) of the sites the resource centers list of that type, a count the
    /// original never resets between the three, so gold's cap counts the stone sites too and
    /// iron's both. A resource with demand wants one at least. With no citizens or no demand
    /// the targets are kept. Returns whether a target changed.
    ///
    /// The demand is the resource manager's counter (`computer::demand`), and the shift is
    /// written back to it, as the original's loop stores it; the citizens are the units of
    /// lists 0 and 2 to 6 (`computer::gatherers`); and a center's sites are the ones it lists
    /// (`computer::centers`).
    fn gather_targets(&self, computer: &mut Computer, world: &World<'_>, citizens: u32) -> bool {
        use crate::scalar::X87;
        let least = computer.demand.iter().fold(100_000i32, |m, d| if *d <= m { *d } else { m });
        if least < 0 {
            for wanted in computer.demand.iter_mut().filter(|d| **d != 0) {
                *wanted = wanted.wrapping_sub(least);
            }
        }
        let mut demand = [0i64; STOCKPILE_SLOTS];
        for (wanted, word) in demand[FOOD..].iter_mut().zip(computer.demand) {
            *wanted = i64::from(word);
        }
        let total: i64 = demand[FOOD..].iter().sum();
        if citizens == 0 || total <= 0 {
            return false;
        }
        let (mut sites, mut changed) = (0u32, false);
        for (slot, wanted) in demand.iter().copied().enumerate().skip(FOOD) {
            if wanted < 0 {
                changed |= computer.targets[slot] != 0;
                computer.targets[slot] = 0;
                continue;
            }
            #[allow(clippy::cast_precision_loss, reason = "fild of 32-bit integers")]
            let share = X87::load_double(wanted as f64) / X87::load_double(total as f64)
                * X87::load_double(f64::from(citizens));
            let rounded = crate::scalar::round_ties_even(share.store());
            let mut target = u32::try_from(rounded).unwrap_or(0);
            if slot != FOOD && slot != WOOD {
                sites += world.centers[usize::from(computer.player)].sites_of_kind(slot);
                target = target.min(sites.saturating_mul(world.rules.combat.gatherers_per_site));
            }
            if wanted > 0 && target < 2 {
                target = 1;
            }
            changed |= target != computer.targets[slot];
            computer.targets[slot] = target;
        }
        assert!(total > 0, "a demand to share");
        assert!(computer.targets[..FOOD].iter().all(|t| *t == 0), "slots 0 and 1 hold none");
        changed
    }
}

/// Adds a request at the back.
pub(super) fn push(computer: &mut Computer, request: Request) {
    computer.file(usize::from(computer.request_count), request);
    assert!(usize::from(computer.request_count) <= REQUESTS_MAX);
    assert!(request.count > 0 || request.building, "a request asks for something");
}

#[cfg(test)]
mod tests {
    use super::super::{ATTRIBUTE_COUNT, Attribute, Computers, Difficulty, Roster};
    use crate::world::tests::Fixture;

    const ROSTER: Roster =
        Roster { citizen: 2, town_center: 4, house: None, barracks: None, soldiers: [None; 4] };

    /// Two lands split by a channel of deep water, the base and a citizen on the western one.
    /// The tree nearest the base stands across the channel; the wood search passes it over for
    /// the farther tree on the citizen's own land (`FindWoodGatherSite` 0048c060 keeps only
    /// forests in the citizen's area). Before, the citizen was sent across the water and stood
    /// on the shore for good (Large Islands, seed 7: eight of player 2's citizens). The list
    /// puts the nearer forest first (`RefreshResourceSites_0048b778`), and each tree here is a
    /// forest of one tile, which is not asked once 8 gatherers are requested.
    #[test]
    fn wood_is_sought_on_the_citizen_s_own_land() {
        let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        let mut fixture = Fixture::sized(24);
        // Class 3 a tree that blocks, as the forests take it (`crate::forest_areas`).
        fixture.classes[3].unit_class = 1;
        fixture.classes[3].blocks = true;
        let mut world = fixture.world(3);
        let side = world.map().side();
        for x in 20..24 {
            for y in 0..side {
                world.map_mut().set_class(x, y, crate::map::TILE_CLASS_DEEP_WATER);
            }
        }
        let across = world.spawn(0, 3, 26.5, 24.5, None).unwrap();
        let home = world.spawn(0, 3, 14.5, 11.5, None).unwrap();
        world.analyze_map();
        world.spawn(1, 4, 14.5, 24.5, None).unwrap();
        let citizen = world.spawn(1, 2, 16.5, 24.5, None).unwrap();
        world.build_sub_sectors();
        let computers = Computers::new(&world, 1 << 1, &attributes, ROSTER, Difficulty::Medium);
        let computer = computers.computer(&world, 1);
        let base = super::super::gatherers::base_point(&world, &computer);
        let mut forests = world.gatherers[1].forests;
        forests.list(&world, Some(base));
        world.gatherers[1].forests = forests;
        let tile = |id: u32| world.unit(id).unwrap().tile();
        let area = |id: u32| world.area_at(tile(id));
        assert_ne!(area(across), area(citizen), "the near tree is across the water");
        assert_eq!(area(home), area(citizen), "the far tree is on the citizen's land");
        let forest = |id: u32| world.forest_at(tile(id)).unwrap();
        assert_eq!(forests.ids(), &[forest(across), forest(home)], "the nearer forest first");
        let site = |requested: u32| {
            super::super::forests::wood_site(&world, &computer, (requested, Some(citizen)))
        };
        assert_eq!(site(1), Some(home), "the tree on its own land");
        assert_eq!(site(8), None, "a forest of one tile for fewer than 8");
    }

    /// The gatherer targets (`ComputeGathererTargets_0048d0a2`): a demand of 60 food,
    /// 30 stone, 100 gold and 10 iron splits 40 citizens 12, 0, 6, 20 and 2, rounded from the
    /// x87's shares; with one stone site and one gold site gold is held to 12, six a site of
    /// the stone and gold sites both (the count is never reset between the minerals), and iron,
    /// with no site of its own, still to 12, so it keeps its 2. Wood, with no demand, wants
    /// none. With no demand the targets are kept, and so with no citizens.
    #[test]
    fn gatherer_targets_follow_demand_within_the_sites() {
        let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        let mut fixture = Fixture::new();
        fixture.classes.resize(8, crate::classes::Class::default());
        let tree = fixture.classes[3];
        fixture.classes[5] = crate::classes::Class { resource_type: 4, ..tree };
        fixture.classes[6] = crate::classes::Class { resource_type: 5, ..tree };
        fixture.classes[7] = crate::classes::Class { tech_id: 9400, ..fixture.classes[1] };
        fixture.techs.push(crate::techs::Tech {
            id: 9400,
            costs: [0, 0, 60, 0, 30, 100, 10],
            object: 7,
            ..crate::techs::Tech::default()
        });
        let mut world = fixture.world(3);
        let stone = world.spawn(0, 5, 5.5, 5.5, None).unwrap();
        let gold = world.spawn(0, 6, 6.5, 6.5, None).unwrap();
        let computers = Computers::new(&world, 1 << 1, &attributes, ROSTER, Difficulty::Medium);
        let mut computer = computers.computer(&world, 1);
        computer.base = (6, 5);
        // One center listing both sites: stone holds 6 gatherers, gold's cap counts the stone
        // site too (12), and iron's both (12).
        let mut center = super::super::centers::Center::founded(stone, 4);
        assert!(center.push(gold, 5));
        world.centers[1].count = 1;
        world.centers[1].centers[0] = center;
        super::super::demand::add_class(&mut computer, &world, 7, 1);
        assert!(computers.gather_targets(&mut computer, &world, 40), "targets changed");
        assert_eq!(computer.targets, [0, 0, 12, 0, 6, 12, 2], "the shares within the sites");
        assert!(!computers.gather_targets(&mut computer, &world, 0), "no citizens: kept");
        computer.demand = [0; super::super::demand::DEMANDED];
        assert!(!computers.gather_targets(&mut computer, &world, 40), "no demand: kept");
        assert_eq!(computer.targets, [0, 0, 12, 0, 6, 12, 2], "kept");
        // A demand below 0 shifts every other demand up by it, written back (`+0x134`).
        computer.demand = [-5, 0, 10, 0, 0];
        computers.gather_targets(&mut computer, &world, 40);
        assert_eq!(computer.demand, [0, 0, 15, 0, 0], "the shift kept");
    }
}
