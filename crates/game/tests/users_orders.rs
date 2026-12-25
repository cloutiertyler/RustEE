//! Property tests of the simulation on the user's scenarios (`game/campaigns`, `game/data/db`,
//! git-ignored), skipped when they are absent. A seed makes a stream of orders (`orders_at`):
//! every kind of command, with random selections and targets, dead units, other players' units,
//! ids no unit has and points off the map. Three properties hold for every seed:
//!
//! 1. Determinism: two worlds from the same file given the same orders agree on the checksum
//!    after every tick, and so does a world saved in the middle of the game and loaded into a
//!    fresh one.
//! 2. The orders never panic, and the world keeps its invariants (`invariants`).
//! 3. The orders do something: a stream every command of which was ignored would pass the
//!    first two properties by doing nothing, so the runs count the commands taken.

use game::command::{Action, Command, NO_TARGET, Queued};
use game::world::{PLAYER_COUNT_MAX, World};
use std::{collections::BTreeSet, fs, panic, path::PathBuf};

mod orders_support;
use orders_support::{Data, campaign_paths, data, with_blank_world, with_world};

/// A xorshift64* generator: one seed, one stream.
struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Rng {
        Rng(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1)
    }

    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }

    /// A number below `limit`, which is not zero.
    fn below(&mut self, limit: u32) -> u32 {
        assert!(limit > 0, "a limit");
        u32::try_from(self.next() >> 33).unwrap() % limit
    }

    fn chance(&mut self, one_in: u32) -> bool {
        self.below(one_in) == 0
    }
}

/// What the order generator reads of a world: who is there to be ordered.
struct Pool {
    /// The map's side in tiles.
    side: u32,
    players: u8,
    class_count: u16,
    tech_ids: Vec<i32>,
    /// Every living unit's id, and each player's.
    all: Vec<u32>,
    own: Vec<Vec<u32>>,
    /// Ids of units that are gone: dead, or never placed.
    dead: Vec<u32>,
}

impl Pool {
    fn of(world: &World<'_>, data: &Data) -> Pool {
        let players = world.player_count();
        let mut pool = Pool {
            side: world.map().side(),
            players,
            class_count: u16::try_from(data.classes.len()).unwrap(),
            tech_ids: data.techs.iter().map(|t| t.id).collect(),
            all: Vec::new(),
            own: vec![Vec::new(); usize::from(players)],
            dead: Vec::new(),
        };
        for unit in world.units() {
            if unit.alive {
                // One standing with no hit points is named as often as eight others.
                for _ in 0..if unit.hit_points == 0 { 8 } else { 1 } {
                    pool.all.push(unit.id);
                    pool.own[usize::from(unit.owner)].push(unit.id);
                }
            } else {
                pool.dead.push(unit.id);
            }
        }
        pool
    }

    /// A unit id for a player's order: usually its own, sometimes another's, a dead unit's, or
    /// one that never was.
    fn unit(&self, rng: &mut Rng, player: u8) -> u32 {
        let own = &self.own[usize::from(player) % self.own.len()];
        let pick = |list: &Vec<u32>, rng: &mut Rng| {
            (!list.is_empty()).then(|| list[rng.below(u32::try_from(list.len()).unwrap()) as usize])
        };
        match rng.below(20) {
            0..=11 => pick(own, rng),
            12..=15 => pick(&self.all, rng),
            16 | 17 => pick(&self.dead, rng),
            _ => None,
        }
        .unwrap_or_else(|| match rng.below(4) {
            0 => 0,
            1 => u32::MAX,
            2 => rng.below(1 << 20),
            _ => u32::try_from(rng.next() >> 32).unwrap(),
        })
    }

    /// A target: any unit's id, or the click on no unit.
    fn target(&self, rng: &mut Rng, player: u8) -> u32 {
        if rng.chance(8) {
            return NO_TARGET;
        }
        let whose = rng_player(rng, self.players, player);
        self.unit(rng, whose)
    }

    /// A tile, mostly on the map, sometimes on its edge or beyond.
    fn tile(&self, rng: &mut Rng) -> (u16, u16) {
        let axis = |rng: &mut Rng| -> u16 {
            let side = self.side;
            let value = match rng.below(20) {
                0 => 0,
                1 => side.saturating_sub(1),
                2 => side,
                3 => side + 1,
                4 => 0xffff,
                5 => rng.below(0x1_0000),
                _ => rng.below(side),
            };
            u16::try_from(value.min(0xffff)).unwrap()
        };
        (axis(rng), axis(rng))
    }

    fn class(&self, rng: &mut Rng) -> u16 {
        match rng.below(10) {
            0 => u16::MAX,
            1 => self.class_count + u16::try_from(rng.below(3)).unwrap(),
            _ => u16::try_from(rng.below(u32::from(self.class_count))).unwrap(),
        }
    }

    fn tech(&self, rng: &mut Rng) -> i32 {
        match rng.below(12) {
            0 => i32::MIN,
            1 => -1,
            2 => i32::try_from(rng.next() >> 33).unwrap(),
            _ => self.tech_ids[rng.below(u32::try_from(self.tech_ids.len()).unwrap()) as usize],
        }
    }
}

/// Mostly the player itself, sometimes another's.
fn rng_player(rng: &mut Rng, players: u8, player: u8) -> u8 {
    if rng.chance(3) { u8::try_from(rng.below(u32::from(players))).unwrap() } else { player }
}

/// How many kinds of action there are: [`kind_of`] numbers them, and `make` builds each.
const KINDS: u32 = 67;

/// The number of an action's kind. The match has no catch-all, so a new action kind fails the
/// build here until the generator makes it.
fn kind_of(action: &Action) -> u32 {
    match action {
        // Leaving and resigning from the options form are one kind: the player goes.
        Action::Resign | Action::Concede | Action::GameSaved => 0,
        Action::Chat { .. } => 1,
        Action::Move { .. } => 2,
        Action::Attack { .. } => 3,
        Action::Train { .. } => 4,
        Action::Research { .. } => 5,
        Action::Build { .. } => 6,
        Action::Construct { .. } => 7,
        Action::Gather { .. } => 8,
        Action::SetStance { .. } => 9,
        Action::MoveAt { .. } => 10,
        Action::Tribute { .. } => 11,
        Action::AddRemoveResources { .. } => 12,
        Action::Cast { .. } => 13,
        Action::CastOn { .. } => 14,
        Action::Stop { .. } => 15,
        Action::SetBehavior { .. } => 16,
        Action::Explore { .. } => 17,
        Action::Dequeue { .. } => 18,
        Action::Delete { .. } => 19,
        Action::SetRally { .. } => 20,
        Action::Improve { .. } => 21,
        Action::Unimprove { .. } => 22,
        Action::Garrison { .. } => 23,
        Action::Patrol { .. } => 24,
        Action::Load { .. } => 25,
        Action::Unload { .. } => 26,
        Action::Select { .. } => 27,
        Action::Unselect { .. } => 28,
        Action::AttackGround { .. } => 29,
        Action::Lock { .. } => 30,
        Action::Heal { .. } => 31,
        Action::Replant { .. } => 32,
        Action::Disband { .. } => 33,
        Action::SelfDestruct { .. } => 34,
        Action::AirportCommand { .. } => 35,
        Action::ClearAirport { .. } => 36,
        Action::Scramble { .. } => 37,
        Action::Queue { .. } => 38,
        Action::ReturnToBase { .. } => 39,
        Action::SmartFarmers { .. } => 40,
        Action::UnloadPassenger { .. } => 41,
        Action::CancelProduction { .. } => 42,
        Action::Flare { .. } => 43,
        Action::GameSpeed { .. } => 44,
        Action::GroupMove { .. } => 45,
        Action::Member { .. } => 46,
        Action::BuildGate { .. } => 47,
        Action::ReportStatistics { .. } => 48,
        Action::DropOff { .. } => 49,
        Action::BuildWall { .. } => 50,
        Action::AttackPlayers { .. } => 51,
        Action::SortSelection { .. } => 52,
        Action::ShiftMode { .. } => 53,
        Action::GroupFormation { .. } => 54,
        Action::DeleteLeader => 55,
        Action::Cheat { .. } => 56,
        Action::IncrementEpoch => 57,
        Action::ToggleWorldVisible => 58,
        Action::Produce { .. } => 59,
        Action::Unproduce { .. } => 66,
        Action::PlaceBuilding { .. } => 60,
        Action::CivilizationTimerExpired { .. } => 61,
        Action::CivilizationPurchase { .. } => 62,
        Action::CivilizationRequest { .. } => 63,
        Action::IncrementRallyTimer { .. } => 64,
        Action::ClickPoint { .. } => 65,
        Action::Gesture { .. } => 67,
    }
}

/// A game speed, as an `f32`'s bits: the keypad's steps, and now and then something no keypad
/// sends.
fn speed(rng: &mut Rng) -> u32 {
    const STEPS: [f32; 6] = [0.5, 1.0, 1.5, 2.0, 4.0, 8.0];
    match rng.below(12) {
        0 => f32::NAN.to_bits(),
        1 => 0.0f32.to_bits(),
        2 => (-1.0f32).to_bits(),
        3 => u32::try_from(rng.next() >> 32).unwrap(),
        _ => STEPS[rng.below(6) as usize].to_bits(),
    }
}

/// One action of `kind` for `player`, its fields drawn from `pool`.
fn make(kind: u32, rng: &mut Rng, pool: &Pool, player: u8) -> Action {
    let unit = |rng: &mut Rng| pool.unit(rng, player);
    let target = |rng: &mut Rng| pool.target(rng, player);
    let byte = |rng: &mut Rng, limit: u32| u8::try_from(rng.below(limit)).unwrap();
    let other = |rng: &mut Rng| byte(rng, u32::from(pool.players) + 1);
    let resource = |rng: &mut Rng| byte(rng, 9);
    // Amounts stay under 2^24: the original adds them as signed words, so an amount of 2^31 or
    // more makes a negative stockpile there as here (`World::order_add_remove`), which the
    // invariant that no stockpile is negative rules out.
    let amount = |rng: &mut Rng| match rng.below(4) {
        0 => rng.below(1 << 24),
        _ => rng.below(5000),
    };
    match kind {
        // An even player leaves, an odd one resigns from the options form; no draw, so the
        // streams stay as they were before resigning was told apart.
        0 if player % 2 == 0 => Action::Resign,
        0 => Action::Concede,
        1 => {
            let text: Vec<u8> = (0..=rng.below(game::chat::LINE_BYTES_MAX_U32))
                .map(|_| u8::try_from(rng.below(256)).unwrap())
                .collect();
            Action::Chat { line: game::chat::Line::new(&text).unwrap() }
        }
        2 => Action::Move { unit: unit(rng), goal: pool.tile(rng) },
        3 => Action::Attack { unit: unit(rng), target: target(rng) },
        4 => Action::Train { building: unit(rng), class: pool.class(rng) },
        5 => Action::Research { building: unit(rng), tech: pool.tech(rng) },
        6 => Action::Build { unit: unit(rng), class: pool.class(rng), tile: pool.tile(rng) },
        7 => Action::Construct { unit: unit(rng), target: target(rng) },
        8 => Action::Gather { unit: unit(rng), target: target(rng) },
        9 => Action::SetStance { other: other(rng), war: rng.chance(2) },
        10 => Action::MoveAt {
            unit: unit(rng),
            goal: pool.tile(rng),
            pace: u16::try_from(rng.below(1000)).unwrap(),
        },
        11 => Action::Tribute { to: other(rng), resource: resource(rng), amount: amount(rng) },
        12 => Action::AddRemoveResources {
            player: other(rng),
            resource: resource(rng),
            amount: amount(rng),
            add: rng.chance(2),
        },
        13 => Action::Cast { unit: unit(rng), tech: pool.tech(rng), tile: pool.tile(rng) },
        14 => Action::CastOn {
            unit: unit(rng),
            tech: pool.tech(rng),
            target: target(rng),
            tile: pool.tile(rng),
        },
        15 => Action::Stop { unit: unit(rng) },
        16 => Action::SetBehavior { unit: unit(rng), stance: byte(rng, 10) },
        17 => Action::Explore { unit: unit(rng) },
        18 => Action::Dequeue { building: unit(rng), tech: pool.tech(rng) },
        19 => Action::Delete { unit: unit(rng) },
        20 => Action::SetRally { building: unit(rng), tile: pool.tile(rng), target: target(rng) },
        21 => Action::Improve { unit: unit(rng), stat: byte(rng, 40) },
        22 => Action::Unimprove { unit: unit(rng), stat: byte(rng, 40) },
        23 => Action::Garrison { unit: unit(rng), container: unit(rng) },
        24 => {
            let (x, y) = pool.tile(rng);
            Action::Patrol { unit: unit(rng), x, y }
        }
        25 => Action::Load { unit: unit(rng), transport: unit(rng) },
        _ => make_late(kind, rng, pool, player),
    }
}

/// The kinds from 26: [`make`]'s second half.
/// A member of an order the world runs as members: attack ground and drop off, and those
/// `game::selection_orders` runs on the list, with a unit or a tile for its fields (patrol's
/// town, −1), shift flags past 1, which make no plain order, and any of the marks.
fn member(rng: &mut Rng, pool: &Pool, player: u8) -> Action {
    const ORDERS: [u8; 10] = [0x9f, 0x61, 0x4c, 0x51, 0x57, 0x72, 0x73, 0x79, 0x8f, 0x92];
    let order = ORDERS[rng.below(10) as usize];
    let (x, y) = pool.tile(rng);
    let tiled = matches!(order, 0x9f | 0x72);
    let a = if tiled {
        u32::from(x)
    } else if order == 0x73 {
        u32::MAX
    } else {
        pool.unit(rng, player)
    };
    let b = if tiled { u32::from(y) } else { rng.below(3) };
    let marks = u8::try_from(rng.below(4)).unwrap() << 5;
    Action::Member { order, unit: pool.unit(rng, player), a, b, marks }
}

/// A part of a civilization purchase for any player, the world's and absent ones too: codes of
/// any category and slot (now and then a word no category holds), a count up to the part's,
/// and any marks, so parts arrive alone, out of order and twice.
fn civilization_purchase(rng: &mut Rng, pool: &Pool) -> Action {
    use game::civilization_purchase::CODES_PER_PART;
    let player = u8::try_from(rng.below(u32::from(pool.players) + 2)).unwrap();
    let mut codes = [0u16; CODES_PER_PART];
    for code in &mut codes {
        *code = if rng.chance(8) {
            u16::try_from(rng.below(1 << 16)).unwrap()
        } else {
            game::civilization_record::pack(rng.below(36), 1 + rng.below(37))
        };
    }
    let count = u8::try_from(rng.below(u32::try_from(CODES_PER_PART).unwrap() + 1)).unwrap();
    let (first, last) = (rng.chance(2), rng.chance(2));
    Action::CivilizationPurchase { player, codes, count, first, last }
}

/// A part of a civilization request, which the host runs: a purchase's fields and any premade
/// check.
fn civilization_request(rng: &mut Rng, pool: &Pool) -> Action {
    let Action::CivilizationPurchase { player, codes, count, first, last } =
        civilization_purchase(rng, pool)
    else {
        unreachable!("a purchase's part");
    };
    let premade = rng.chance(2);
    Action::CivilizationRequest { player, codes, count, first, last, premade }
}

fn make_late(kind: u32, rng: &mut Rng, pool: &Pool, player: u8) -> Action {
    let unit = |rng: &mut Rng| pool.unit(rng, player);
    let target = |rng: &mut Rng| pool.target(rng, player);
    let byte = |rng: &mut Rng, limit: u32| u8::try_from(rng.below(limit)).unwrap();
    match kind {
        26 => {
            let (x, y) = pool.tile(rng);
            Action::Unload { transport: unit(rng), x, y }
        }
        27 => Action::Select { unit: unit(rng) },
        28 => Action::Unselect { unit: unit(rng) },
        29 => Action::AttackGround { unit: unit(rng), tile: pool.tile(rng) },
        30 => Action::Lock { unit: unit(rng), locked: rng.chance(2) },
        31 => Action::Heal { unit: unit(rng), target: target(rng) },
        32 => Action::Replant { granary: unit(rng) },
        33 => Action::Disband { unit: unit(rng) },
        34 => Action::SelfDestruct { unit: unit(rng) },
        35 => Action::AirportCommand {
            airport: unit(rng),
            command: byte(rng, 20),
            tile: pool.tile(rng),
            target: rng.chance(2).then(|| target(rng)),
            append: rng.chance(3),
        },
        36 => Action::ClearAirport { airport: unit(rng) },
        37 => Action::Scramble { unit: unit(rng), tile: pool.tile(rng) },
        38 => Action::Queue { unit: unit(rng), order: queued(rng, pool, player) },
        39 => Action::ReturnToBase { unit: unit(rng), airport: unit(rng) },
        40 => Action::SmartFarmers { unit: unit(rng), granary: unit(rng), first: rng.chance(2) },
        41 => Action::UnloadPassenger { transport: unit(rng), unit: unit(rng) },
        42 => Action::CancelProduction { building: unit(rng) },
        43 => Action::Flare { tile: pool.tile(rng) },
        44 => Action::GameSpeed { speed: speed(rng) },
        45 => Action::GroupMove {
            unit: unit(rng),
            x: (pool.tile(rng).0 as f32 + 0.5).to_bits(),
            y: (pool.tile(rng).1 as f32 + 0.5).to_bits(),
            yaw: (rng.below(628) as f32 / 100.0).to_bits(),
            settings: u16::from(byte(rng, 32)) | if rng.chance(2) { 0x100 } else { 0 },
        },
        46 => member(rng, pool, player),
        47 => Action::BuildGate {
            tech: pool.tech(rng),
            tile: pool.tile(rng),
            orientation: byte(rng, 6),
        },
        48 => Action::ReportStatistics { clicks: rng.below(1000), selections: rng.below(1000) },
        49 => Action::DropOff { unit: unit(rng), building: unit(rng) },
        50 => Action::BuildWall {
            unit: unit(rng),
            start: pool.tile(rng),
            end: pool.tile(rng),
            tech: pool.tech(rng),
            marks: byte(rng, 4),
        },
        51 => Action::AttackPlayers { defend: rng.chance(2) },
        // Any order's type, the sorting ones among them, at a unit or at none.
        52 => Action::SortSelection {
            order: byte(rng, 256),
            target: if rng.chance(4) { u32::MAX } else { target(rng) },
        },
        53 => Action::ShiftMode { on: rng.chance(2), clock: rng.below(1 << 20) },
        54 => Action::GroupFormation {
            message: [0x78, 0x83, 0x84, byte(rng, 256)][usize::try_from(rng.below(4)).unwrap()],
            value: byte(rng, 24),
        },
        55 => Action::DeleteLeader,
        56 => Action::Cheat { code: rng.below(0x1d), argument: rng.below(20) },
        57 => Action::IncrementEpoch,
        58 => Action::ToggleWorldVisible,
        59 => Action::Produce { named: target(rng), tech: pool.tech(rng), five: rng.chance(3) },
        66 => Action::Unproduce { named: target(rng), tech: pool.tech(rng), five: rng.chance(3) },
        // A point near a tile the pool knows, or any bits at all.
        60 => {
            let (x, y) = pool.tile(rng);
            let near =
                |t: u16, rng: &mut Rng| (f32::from(t) + f32::from(byte(rng, 4)) * 0.25).to_bits();
            let (x, y) = if rng.chance(8) {
                (rng.below(u32::MAX), y.into())
            } else {
                (near(x, rng), near(y, rng))
            };
            Action::PlaceBuilding { x, y, tech: pool.tech(rng), shift: rng.chance(3) }
        }
        61 => Action::CivilizationTimerExpired { warning: rng.chance(2) },
        62 => civilization_purchase(rng, pool),
        63 => civilization_request(rng, pool),
        64 => Action::IncrementRallyTimer { airport: unit(rng), queue: byte(rng, 5) },
        65 => click_point(rng, pool),
        _ => unreachable!("{KINDS} kinds"),
    }
}

/// A shift-queued order of any kind.
fn queued(rng: &mut Rng, pool: &Pool, player: u8) -> Queued {
    let unit = |rng: &mut Rng| pool.unit(rng, player);
    let target = |rng: &mut Rng| pool.target(rng, player);
    match rng.below(8) {
        0 => Queued::Move { goal: pool.tile(rng) },
        1 => Queued::Attack { target: target(rng) },
        2 => Queued::AttackGround { tile: pool.tile(rng) },
        3 => Queued::Gather { target: target(rng) },
        4 => Queued::Construct { target: target(rng) },
        5 => Queued::Build { class: pool.class(rng), tile: pool.tile(rng) },
        6 => Queued::ReturnToBase { airport: unit(rng) },
        _ => Queued::Rally { tile: pool.tile(rng), target: target(rng) },
    }
}

/// A click at a point of a tile the pool knows, or any bits at all.
fn click_point(rng: &mut Rng, pool: &Pool) -> Action {
    let (x, y) = pool.tile(rng);
    let on = |t: u16, rng: &mut Rng| (f32::from(t) + rng.below(8) as f32 / 8.0).to_bits();
    let (x, y) = (on(x, rng), on(y, rng));
    Action::ClickPoint { x: if rng.chance(8) { rng.below(u32::MAX) } else { x }, y }
}

/// The orders of one tick of a seed: a function of the seed, the tick and the world, so that
/// two identical worlds get identical orders. Most ticks have none; a busy one has up to four.
/// `resign` lets a stream end a player's game, which it otherwise does not.
fn orders_at(seed: u64, world: &World<'_>, data: &Data, resign: bool) -> Vec<Command> {
    let tick = world.tick();
    let mut rng = Rng::new(seed ^ (u64::from(tick) << 32) ^ 0x6f72_6465_7273);
    if !rng.chance(2) {
        return Vec::new();
    }
    let pool = Pool::of(world, data);
    let mut commands = Vec::new();
    for sequence in 0..=rng.below(4) {
        // The person (player 1) and the computer slots; now and then the world's slot or one
        // that is not there.
        let player = match rng.below(40) {
            0 => 0,
            1 => pool.players.wrapping_add(1),
            _ => u8::try_from(1 + rng.below(u32::from(pool.players) - 1)).unwrap(),
        };
        let mut kind = rng.below(KINDS);
        if kind == 0 && !resign {
            kind = 2;
        }
        let action = make(kind, &mut rng, &pool, player);
        assert_eq!(kind_of(&action), kind, "{action:?}");
        commands.push(Command { tick, player, sequence, action });
    }
    commands
}

/// What a run of a stream did.
#[derive(Debug, Default, PartialEq, Eq)]
struct Trace {
    /// The world's checksum after each tick.
    sums: Vec<u64>,
    /// The original's checksum after each tick.
    originals: Vec<u32>,
    accepted: u32,
    rejected: u32,
}

/// Checks what must hold of any world: every living unit stands on the map or is held, ids are
/// unique and found, and no stockpile is negative.
fn invariants(world: &World<'_>, context: &str) {
    let side = world.map().side() as f32;
    let mut seen = BTreeSet::new();
    assert!(world.units().len() <= game::units::UNIT_COUNT_MAX as usize, "{context}: room");
    for unit in world.units() {
        assert!(usize::from(unit.owner) < PLAYER_COUNT_MAX, "{context}: owner of {unit:?}");
        assert!(seen.insert(unit.id), "{context}: id {} twice", unit.id);
        assert_eq!(world.unit(unit.id).map(|u| u.id), Some(unit.id), "{context}: lookup");
        if !unit.alive {
            continue;
        }
        // Some hit points, or none after a change of hands or a builder's bad step.
        assert!(world.sound(unit), "{context}: the living have health: {unit:?}");
        assert!(world.player(unit.owner).is_some(), "{context}: owner is a player: {unit:?}");
        // An airplane or bird may fly off the map, standing on the map's nearest tile
        // (`game::off_map`).
        if let Some((x, y)) = unit.off_map {
            assert!(unit.x.is_finite() && unit.y.is_finite(), "{context}: a point: {unit:?}");
            assert!(world.map().tile(x.into(), y.into()).is_some(), "{context}: {unit:?}");
        } else if !unit.held {
            let inside = |v: f32| v.is_finite() && (0.0..side).contains(&v);
            assert!(inside(unit.x) && inside(unit.y), "{context}: off the map: {unit:?}");
        }
    }
    for player in 0..world.player_count() {
        let Some(state) = world.player(player) else { continue };
        for (slot, amount) in state.stockpile.iter().enumerate() {
            // Slots 0 and 1 hold no resource, but the original lets an add-or-remove order
            // name them (`World::order_add_remove`), so only the resources are checked.
            assert!(
                slot < 2 || *amount >= 0,
                "{context}: player {player} slot {slot} holds {amount}"
            );
        }
    }
}

/// Plays `ticks` ticks of the stream `seed` on `world`, from its current tick. A panic is
/// reported with the seed, the tick and the tick's orders, and goes on.
fn play(
    world: &mut World<'_>,
    data: &Data,
    seed: u64,
    ticks: u32,
    name: &str,
    resign: bool,
) -> Trace {
    let mut trace = Trace::default();
    let counters = game::parity::OriginalCounters::default();
    for _ in 0..ticks {
        let orders = orders_at(seed, world, data, resign);
        for command in &orders {
            match world.submit(*command) {
                Ok(()) => trace.accepted += 1,
                Err(_) => trace.rejected += 1,
            }
        }
        let tick = world.tick();
        let stepped = panic::catch_unwind(panic::AssertUnwindSafe(|| world.step()));
        if let Err(cause) = stepped {
            eprintln!("{name}: seed {seed}, tick {tick}, orders {orders:#?}");
            panic::resume_unwind(cause);
        }
        trace.sums.push(world.checksum());
        trace.originals.push(world.original_checksum(counters));
        if tick % 25 == 0 {
            invariants(world, &format!("{name}: seed {seed}, tick {tick}"));
        }
    }
    invariants(world, &format!("{name}: seed {seed}, the end"));
    trace
}

/// The scenarios the tests play: a spread of the user's, by name, and the first few otherwise.
fn scenarios() -> Vec<PathBuf> {
    let all = campaign_paths();
    let wanted = ["waterloo", "the basics", "hastings"];
    let mut picked: Vec<PathBuf> = wanted
        .iter()
        .filter_map(|w| all.iter().find(|p| p.to_string_lossy().to_lowercase().contains(w)))
        .cloned()
        .collect();
    if picked.is_empty() {
        picked = all.into_iter().take(3).collect();
    }
    picked
}

/// Seeds the tests try on each scenario, and how long each plays.
const SEEDS: [u64; 2] = [1, 2];
const TICKS: u32 = 600;

/// Scenario `index` of [`scenarios`], when the user has that many. The long checks below are cut
/// into one test per scenario (and per seed), so a test runner that runs tests side by side
/// (`cargo nextest run`) can run the pieces together; each piece does what the one test did for
/// that scenario and seed.
fn scenario_at(index: usize) -> Option<PathBuf> {
    assert!(index < 3, "scenarios() picks at most three");
    scenarios().into_iter().nth(index)
}

/// Defines one test per scenario index and seed index, each calling `$check(scenario, seed)`.
macro_rules! per_scenario_and_seed {
    ($check:ident: $($name:ident $scenario:literal $seed:literal)*) => {
        $( #[test] fn $name() { $check($scenario, $seed); } )*
    };
}

/// Defines one test per scenario index, each calling `$check(scenario)`.
macro_rules! per_scenario {
    ($check:ident: $($name:ident $scenario:literal)*) => {
        $( #[test] fn $name() { $check($scenario); } )*
    };
}

fn name_of(path: &std::path::Path) -> String {
    path.file_stem().unwrap().to_string_lossy().into_owned()
}

/// Every kind has a number and a generator: `make` builds what `kind_of` says it did, for each
/// kind and a hundred draws of each, none of which panics.
#[test]
fn the_generator_makes_every_kind() {
    let rng = &mut Rng::new(9);
    let pool = Pool {
        side: 96,
        players: 4,
        class_count: 300,
        tech_ids: vec![1, 2, 3],
        all: vec![1, 2, 3],
        own: vec![vec![], vec![1], vec![2], vec![3]],
        dead: vec![7],
    };
    for kind in 0..KINDS {
        for _ in 0..100 {
            let action = make(kind, rng, &pool, 1);
            assert_eq!(kind_of(&action), kind, "{action:?}");
        }
    }
    assert_eq!(kind_of(&Action::Resign), 0);
}

/// Two worlds from one file given one stream agree on both checksums after every tick, and the
/// stream acts: some commands are taken and the checksums move.
fn the_same_orders_give_the_same_game(scenario: usize, seed_index: usize) {
    let Some(data) = data() else { return eprintln!("no game/data; skipping") };
    if let Some(path) = scenario_at(scenario) {
        let file = fs::read(&path).unwrap();
        {
            let seed = SEEDS[seed_index];
            let play_once = || {
                with_world(&data, &file, &mut |world, _| {
                    play(world, &data, seed, TICKS, &name_of(&path), false)
                })
            };
            let (first, second) = (play_once(), play_once());
            let at = first.sums.iter().zip(&second.sums).position(|(a, b)| a != b);
            assert_eq!(at, None, "{}: seed {seed}: the first tick that differs", name_of(&path));
            assert_eq!(first, second, "{}: seed {seed}", name_of(&path));
            assert!(first.accepted > 100, "{}: the stream was taken: {first:?}", name_of(&path));
            let moved: BTreeSet<u64> = first.sums.iter().copied().collect();
            assert!(moved.len() > 100, "{}: the game moved", name_of(&path));
        }
        eprintln!("{}: determinism held", name_of(&path));
    }
}

per_scenario_and_seed! { the_same_orders_give_the_same_game:
    the_same_orders_give_the_same_game_0_0 0 0
    the_same_orders_give_the_same_game_0_1 0 1
    the_same_orders_give_the_same_game_1_0 1 0
    the_same_orders_give_the_same_game_1_1 1 1
    the_same_orders_give_the_same_game_2_0 2 0
    the_same_orders_give_the_same_game_2_1 2 1
}

/// A stream that also lets players resign, over a long game, breaks nothing.
fn orders_never_break_the_world(scenario: usize) {
    let Some(data) = data() else { return eprintln!("no game/data; skipping") };
    if let Some(path) = scenario_at(scenario) {
        let file = fs::read(&path).unwrap();
        let seed = 11u64;
        let trace = with_world(&data, &file, &mut |world, _| {
            play(world, &data, seed, 3 * TICKS, &name_of(&path), true)
        });
        eprintln!(
            "{}: seed {seed}: {} orders taken, {} refused",
            name_of(&path),
            trace.accepted,
            trace.rejected
        );
    }
}

per_scenario! { orders_never_break_the_world:
    orders_never_break_the_world_0 0
    orders_never_break_the_world_1 1
    orders_never_break_the_world_2 2
}

/// A game saved in the middle, at the first tick from the cut with no path search waiting (a
/// waiting search is asked for again on loading, by design), and loaded into a fresh world on
/// the same file plays on with the same checksums as the unbroken one under the same stream.
fn a_saved_game_plays_on_under_orders(scenario: usize, seed_index: usize) {
    const CUT: u32 = 300;
    let Some(data) = data() else { return eprintln!("no game/data; skipping") };
    if let Some(path) = scenario_at(scenario) {
        let file = fs::read(&path).unwrap();
        let name = name_of(&path);
        {
            let seed = SEEDS[seed_index];
            let (saved, at, unbroken) = with_world(&data, &file, &mut |world, _| {
                let (mut saved, mut at, mut sums) = (Vec::new(), None, Vec::new());
                for tick in 0..2 * CUT {
                    if tick >= CUT && at.is_none() && world.paths().queue().is_empty() {
                        saved = vec![0u8; 1 << 25];
                        let length = game::save::save(world, &mut saved).unwrap();
                        saved.truncate(length as usize);
                        game::save::rebuild_derived(world);
                        at = Some(tick);
                    }
                    let trace = play(world, &data, seed, 1, &name, false);
                    sums.push(trace.sums[0]);
                }
                (saved, at, sums)
            });
            let Some(at) = at else { return };
            let resumed = with_world(&data, &file, &mut |world, _| {
                game::save::load(world, &saved).unwrap();
                assert_eq!(world.tick(), at, "{name}: the clock came back");
                play(world, &data, seed, 2 * CUT - at, &name, false).sums
            });
            let first = unbroken[at as usize..].iter().zip(&resumed).position(|(a, b)| a != b);
            assert_eq!(first, None, "{name}: seed {seed}: saved at {at}, the first tick differing");
            eprintln!("{name}: seed {seed}: saved at {at}, played on exactly");
        }
    }
}

per_scenario_and_seed! { a_saved_game_plays_on_under_orders:
    a_saved_game_plays_on_under_orders_0_0 0 0
    a_saved_game_plays_on_under_orders_0_1 0 1
    a_saved_game_plays_on_under_orders_1_0 1 0
    a_saved_game_plays_on_under_orders_1_1 1 1
    a_saved_game_plays_on_under_orders_2_0 2 0
    a_saved_game_plays_on_under_orders_2_1 2 1
}

/// Fills a blank map from a seed: units of random classes (any present class, buildings and
/// resources included) for players 1 to 4 at random places, random stances, epochs and well
/// stocked stockpiles, so that production, building and research orders have something to do.
fn populate(world: &mut World<'_>, data: &Data, seed: u64) -> u32 {
    let rng = &mut Rng::new(seed ^ 0x0070_6f70);
    let present: Vec<u16> =
        (0u16..).zip(&data.classes).filter(|(_, c)| c.present).map(|(i, _)| i).collect();
    let side = world.map().side();
    let mut placed = 0;
    for _ in 0..240 {
        let class = present[rng.below(u32::try_from(present.len()).unwrap()) as usize];
        let owner = u8::try_from(1 + rng.below(4)).unwrap();
        let at = |rng: &mut Rng| 1.5 + rng.below(side - 3) as f32;
        let (x, y) = (at(rng), at(rng));
        if world.spawn(owner, class, x, y, None).is_ok() {
            placed += 1;
        }
    }
    for player in 1..=4u8 {
        for other in 1..=4u8 {
            world.set_war(player, other, player != other && rng.chance(2));
        }
        let stock = |rng: &mut Rng| i32::try_from(1000 + rng.below(100_000)).unwrap();
        world.set_stockpile(player, [0, 0, stock(rng), stock(rng), stock(rng), stock(rng), 500]);
        world.set_epoch(player, u8::try_from(rng.below(14)).unwrap());
    }
    placed
}

/// On synthetic maps, a flat blank one of random units, two worlds given one stream agree after
/// every tick, nothing breaks over a longer game with resignations, and the orders are taken.
#[test]
fn orders_hold_on_synthetic_maps() {
    let Some(data) = data() else { return eprintln!("no game/data; skipping") };
    for seed in [21u64, 22] {
        let once = |ticks: u32, resign: bool| {
            with_blank_world(&data, 24, &mut |world| {
                let placed = populate(world, &data, seed);
                assert!(placed > 100, "the map holds its units");
                play(world, &data, seed, ticks, "synthetic", resign)
            })
        };
        let (first, second) = (once(TICKS, false), once(TICKS, false));
        let at = first.sums.iter().zip(&second.sums).position(|(a, b)| a != b);
        assert_eq!(at, None, "seed {seed}: the first tick that differs");
        assert_eq!(first, second, "seed {seed}");
        assert!(first.accepted > 100, "seed {seed}: {first:?}");
        let moved: BTreeSet<u64> = first.sums.iter().copied().collect();
        assert!(moved.len() > 100, "seed {seed}: the game moved");
        let long = once(3 * TICKS, true);
        eprintln!(
            "synthetic seed {seed}: {} orders taken, {} refused",
            long.accepted, long.rejected
        );
    }
}

/// The unit classes a conversion of the game's own can leave with none, whose new owner's maximum
/// may be half the old one's or less: buildings, citizens, priests and prophets. The test below
/// takes the others one time in five.
const OFTEN_NEARLY_DEAD: [i32; 3] = [2, 6, 13];

/// Units left standing with no hit points by a change of hands (`World::give_nearly_dead`), one
/// every few ticks, of every kind the user's data has: soldiers, citizens, ships, aircraft,
/// animals, buildings, carriers with their passengers. They take every kind of order and are in
/// the way of everything the others do, and nothing asserts that the living have hit points: two
/// worlds agree after every tick, one of them put through a save again and again with such units
/// there. Each stands at 0 for good unless something that may
/// (a builder, a deletion, an upgrade) changes it.
fn units_at_none_break_nothing(seed: u64) {
    let Some(data) = data() else { return eprintln!("no game/data; skipping") };
    let once = |reload: bool| {
        with_blank_world(&data, 24, &mut |world| {
            assert!(populate(world, &data, seed) > 100, "the map holds its units");
            let mut rng = Rng::new(seed ^ 0x6e6f_6e65);
            let often = |class: &game::classes::Class| {
                class.present && OFTEN_NEARLY_DEAD.contains(&class.unit_class)
            };
            let often: Vec<u16> =
                (0u16..).zip(&data.classes).filter(|(_, c)| often(c)).map(|(i, _)| i).collect();
            for _ in 0..80 {
                let class = often[rng.below(u32::try_from(often.len()).unwrap()) as usize];
                let at = |rng: &mut Rng| 1.5 + rng.below(world.map().side() - 3) as f32;
                let (x, y) = (at(&mut rng), at(&mut rng));
                // Off the diamond, or where the class cannot stand, there is none.
                let _ = world.spawn(u8::try_from(1 + rng.below(4)).unwrap(), class, x, y, None);
            }
            let (mut sums, mut left, mut kinds) = (Vec::new(), 0u32, BTreeSet::new());
            for _ in 0..40 {
                // Converted from the hook of a tick, as a priest's conversions are made in one.
                let mut turned = false;
                world.step_with(&mut |world| {
                    for _ in 0..if turned { 0 } else { 24 } {
                        let pick = Pool::of(world, &data);
                        let old =
                            pick.all[rng.below(u32::try_from(pick.all.len()).unwrap()) as usize];
                        let kind = data.classes[usize::from(world.unit(old).unwrap().class)];
                        let usual = OFTEN_NEARLY_DEAD.contains(&kind.unit_class);
                        if !usual && !rng.chance(5) {
                            continue;
                        }
                        let owner = u8::try_from(1 + rng.below(4)).unwrap();
                        let Some(new) = world.give_nearly_dead(old, owner) else { continue };
                        let new = world.unit(new).unwrap();
                        assert!(new.alive && new.hit_points == 0, "seed {seed}: {new:?}");
                        (left, turned) = (left + 1, true);
                        kinds.insert(data.classes[usize::from(new.class)].unit_class);
                    }
                });
                sums.push(world.checksum());
                let name = if reload { "at none, reloaded" } else { "at none" };
                sums.extend(play(world, &data, seed, 20, name, false).sums);
                if world.paths().queue().is_empty() && !world.units_waiting() {
                    let mut saved = vec![0u8; 1 << 25];
                    let length = game::save::save(world, &mut saved).unwrap();
                    game::save::rebuild_derived(world);
                    if reload {
                        game::save::load(world, &saved[..length as usize]).unwrap();
                    }
                }
            }
            (sums, left, kinds)
        })
    };
    let (first, second) = (once(false), once(true));
    let at = first.0.iter().zip(&second.0).position(|(a, b)| a != b);
    assert_eq!(at, None, "seed {seed}: the first tick that differs");
    assert!(first.1 > 40, "seed {seed}: {} units left at none", first.1);
    assert!(first.2.len() > 5, "seed {seed}: of the kinds {:?}", first.2);
    eprintln!("seed {seed}: {} units at none, of the kinds {:?}", first.1, first.2);
}

#[test]
fn units_at_none_break_nothing_0() {
    units_at_none_break_nothing(31);
}

#[test]
fn units_at_none_break_nothing_1() {
    units_at_none_break_nothing(32);
}

#[test]
fn units_at_none_break_nothing_2() {
    units_at_none_break_nothing(33);
}
