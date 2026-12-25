//! The agreed game (`crate::agreed`): its terms from made-up tables, and a world started by them.

extern crate std;
use crate::agreed::*;
use crate::computer::{ATTRIBUTE_COUNT, Attribute, Difficulty};
use crate::create_game::PERSON;
use crate::create_game::{BLOCKS, Block, COMPUTER, SPECTATOR};
use crate::world::tests::Fixture;
use std::vec::Vec;

/// A table of `rows` records of `bytes` bytes, as the databases frame them, each filled by
/// `write`.
fn table(rows: u32, bytes: u32, write: &dyn Fn(u32, &mut [u8])) -> Vec<u8> {
    let mut file = Vec::from(rows.to_le_bytes());
    for at in 0..rows {
        let mut record = std::vec![0u8; bytes as usize];
        write(at, &mut record);
        file.extend_from_slice(&record);
    }
    file
}

fn put(record: &mut [u8], at: usize, value: [u8; 4]) {
    record[at..at + 4].copy_from_slice(&value);
}

/// Starting resources with an unlisted template first, then two presets (100 and 200 of each);
/// three variants whose gather factors are 1, 2 and 3; and an empty `dbworld`.
struct Tables {
    resources: Vec<u8>,
    variants: Vec<u8>,
    world: Vec<u8>,
}

impl Tables {
    fn new() -> Tables {
        use db::generated::{dbgamevariant, dbstartingresources, dbworld};
        let resources = table(3, dbstartingresources::RECORD_BYTES, &|at, record| {
            let index = i32::try_from(at).unwrap() - 1;
            put(record, 0x68, index.to_le_bytes());
            for k in 0..5 {
                put(record, 0x70 + 4 * k, (at * 100).to_le_bytes());
            }
        });
        let variants = table(3, dbgamevariant::RECORD_BYTES, &|at, record| {
            put(record, 0xc4, f32::from(u8::try_from(at + 1).unwrap()).to_le_bytes());
        });
        let world = table(0x60, dbworld::RECORD_BYTES, &|_, _| {});
        Tables { resources, variants, world }
    }

    fn files(&self) -> Files<'_> {
        Files { starting_resources: &self.resources, variants: &self.variants, world: &self.world }
    }
}

const ATTRIBUTES: [Attribute; ATTRIBUTE_COUNT] =
    [Attribute { first: 0, second: 0, third: 0.0 }; ATTRIBUTE_COUNT];

fn block(kind: u8, team: u8, citizens: u32) -> Block {
    Block { kind, team, citizens, ..Block::OPEN }
}

fn game() -> Agreed<'static> {
    let mut blocks = [Block::OPEN; BLOCKS];
    blocks[0] = Block { local: true, ..block(PERSON, 1, 5) };
    blocks[2] = block(SPECTATOR, 0, 0);
    blocks[3] = block(COMPUTER, 1, 7);
    blocks[4] = block(COMPUTER, 0, 9);
    Agreed {
        map: b"Continental",
        seed: 77,
        blocks,
        speed: 0,
        map_size: 1,
        starting_epoch: 2,
        ending_epoch: 5,
        variant: 2,
        resources: 1,
        population_limit: 400,
        wonders: 3,
        difficulty: 2,
        victory: true,
        lock_teams: true,
        reveal_map: false,
        cheat_codes: false,
        custom_civilizations: true,
    }
}

/// Every option reaches the terms: the seats in block order, the generator's players without
/// the spectator, their citizens and alliances, the preset and the variant by their places, and
/// the words as sent.
#[test]
fn the_options_become_terms() {
    let tables = Tables::new();
    let terms = Terms::read(&game(), tables.files(), &ATTRIBUTES).unwrap();
    assert_eq!((terms.slots(), terms.seats.placed()), (5, 3));
    assert_eq!((terms.computers(), terms.people()), (0b11000, 0b00110));
    assert_eq!(terms.seats.generator_owners()[..5], [0, 1, 3, 4, 0], "the spectator passed by");
    assert_eq!(terms.citizens()[..4], [5, 7, 9, u32::MAX]);
    assert!(terms.generator_allied(0, 1) && !terms.generator_allied(0, 2), "team 1");
    assert_eq!((terms.script_epoch, terms.epochs), (2, (2, 5)));
    assert_eq!(terms.stockpile, [0, 0, 200, 200, 200, 200, 200], "the second listed preset");
    assert_eq!((terms.resources, terms.variant.0), (1, 3.0));
    assert_eq!((terms.population_limit, terms.victory), (400, (true, 3)));
    assert_eq!(terms.difficulty, Difficulty::Hard);
    assert!(terms.lock_teams && terms.custom_civilizations && !terms.cheat_codes);
}

/// Words out of range are put back as `AssignChecked` (00524b8f) does, not refused: a limit past
/// 4000 becomes 200 (NeoEE's range), an ending epoch past 13 the starting one, a preset and a
/// variant past their lists the first, a difficulty past 2 easy.
#[test]
fn words_out_of_range_are_put_back() {
    let tables = Tables::new();
    let wild = Agreed {
        population_limit: 4001,
        ending_epoch: 14,
        resources: 9,
        variant: 9,
        difficulty: 3,
        ..game()
    };
    let terms = Terms::read(&wild, tables.files(), &ATTRIBUTES).unwrap();
    assert_eq!((terms.population_limit, terms.epochs), (200, (2, 2)));
    assert_eq!((terms.resources, terms.stockpile[2], terms.variant.0), (0, 100, 1.0));
    assert_eq!(terms.difficulty, Difficulty::Easy);
}

/// A random starting epoch reaches the map's script as 14 and the players as the draw from the
/// map's seed, up to the ending epoch.
#[test]
fn a_random_epoch_is_drawn_after_the_map() {
    let tables = Tables::new();
    let mut drawn = Vec::new();
    for seed in (0..40).map(|at| at * 104_729) {
        let random = Agreed { starting_epoch: EPOCH_RANDOM, seed, ..game() };
        let terms = Terms::read(&random, tables.files(), &ATTRIBUTES).unwrap();
        let expected = rts_engine::random::Random::with_state(seed).integer(0, 5);
        assert_eq!(terms.script_epoch, 14, "the script sees no epoch");
        assert_eq!((i32::from(terms.epochs.0), terms.epochs.1), (expected, 5));
        drawn.push(terms.epochs.0);
    }
    assert!(drawn.iter().any(|e| *e != drawn[0]), "the seed decides");
}

/// What no map can be made for is refused: no script, a size with no dimensions, one player
/// and a spectator.
#[test]
fn what_cannot_be_built_is_refused() {
    let tables = Tables::new();
    let read = |agreed: Agreed<'_>| Terms::read(&agreed, tables.files(), &ATTRIBUTES).err();
    assert_eq!(read(Agreed { map: b"", ..game() }), Some(Error::Script));
    assert_eq!(read(Agreed { map_size: 6, ..game() }), Some(Error::Size));
    let mut blocks = [Block::OPEN; BLOCKS];
    (blocks[0], blocks[1]) = (block(PERSON, 0, 5), block(SPECTATOR, 0, 0));
    assert_eq!(read(Agreed { blocks, ..game() }), Some(Error::Players));
    let files = Files { world: &[1, 2], ..tables.files() };
    assert_eq!(Terms::read(&game(), files, &ATTRIBUTES), Err(Error::Table("dbworld")));
}

/// The start gives a world its terms: each seat's stockpile, epochs, stance and points (none for
/// the spectator, who is out), the limit, the locks, and the computer seats' draws before any
/// unit is made.
#[test]
fn the_start_gives_the_world_its_terms() {
    let tables = Tables::new();
    // The fixture holds four slots: the person, the spectator and one computer player.
    let mut agreed = game();
    agreed.blocks[4] = Block::OPEN;
    let terms = Terms::read(&agreed, tables.files(), &ATTRIBUTES).unwrap();
    let terms = Terms { civilization_points: 100, ..terms };
    let mut fixture = Fixture::sized(32);
    fixture.players = terms.slots();
    let mut world = fixture.world(terms.seed);
    let lent = Lent { animals: &[], herds: &mut [], categories: &[] };
    let facing = Some(1.25);
    let placed = [
        Placed { owner: 1, class: 2, x: 30.5, y: 30.5, facing },
        Placed { owner: 0, class: 2, x: 36.5, y: 36.5, facing: None },
    ];
    assert_eq!(world.start_agreed(&terms, &placed, lent, &[]), 2);
    for player in [1, 3] {
        let state = world.player(player).unwrap();
        assert_eq!((state.stockpile[2], state.epoch), (200, 2), "player {player}");
        assert_eq!(world.highest_epoch(player), 5);
        assert_eq!(world.civilization_points(player), 100);
    }
    assert!(world.player(2).unwrap().defeated, "the spectator is out");
    assert_eq!(world.civilization_points(2), 0);
    assert!(!world.at_war(1, 3) && world.at_war(1, 2), "team 1 is allied, the spectator not");
    assert_eq!(world.options().teams_locked, 1);
    assert_eq!(world.handicap_level(), 2, "hard, for the fights of people with computers");
    assert_eq!(world.options().cheats_allowed, 0);
    let nature = (world.player(0).unwrap().epoch, world.highest_epoch(0));
    assert_eq!(nature, (2, 5), "the world's own tree starts with the others (0052f327)");
    let yaws: Vec<f32> = world.units().iter().map(|u| u.yaw).collect();
    assert_eq!(yaws, [1.25, core::f32::consts::PI], "turned as given, else as made");
}

/// The active list of a generated game runs by tile x, not in the order the script placed the
/// units (`SetUpGame` ends with 00530989 for every game); in a column the unit queued last, the
/// higher player's, comes first. The walk goes back to front, so from the highest x.
#[test]
fn a_generated_game_walks_its_units_by_column() {
    let tables = Tables::new();
    let mut agreed = game();
    agreed.blocks[4] = Block::OPEN;
    let terms = Terms::read(&agreed, tables.files(), &ATTRIBUTES).unwrap();
    let mut fixture = Fixture::sized(32);
    fixture.players = terms.slots();
    let mut world = fixture.world(terms.seed);
    let lent = Lent { animals: &[], herds: &mut [], categories: &[] };
    let at = |owner, x, y| Placed { owner, class: 2, x, y, facing: None };
    let placed = [at(3, 30.5, 30.5), at(1, 36.5, 36.5), at(1, 30.5, 40.5), at(0, 26.5, 30.5)];
    assert_eq!(world.start_agreed(&terms, &placed, lent, &[]), 4);
    let owners: Vec<(u8, u32)> = world.units().iter().map(|u| (u.owner, u.activation)).collect();
    let stamp = |index: usize| owners[index].1;
    assert!(stamp(3) < stamp(0), "x 26 before x 30");
    assert!(stamp(0) < stamp(2), "player 3's before player 1's in the column");
    assert!(stamp(2) < stamp(1), "x 36 last");
}

/// A generated game's starting building clears the scenery already painted under it, for the
/// start is no load (`DAT_00918e98` clear in 006368f4): NeoEE's save of the game rich 962 at tick
/// 1,000 has no log at (47, 27), where player 6's Capitol stands, and the port's had. One beside
/// the building stays.
#[test]
fn a_starting_building_clears_the_scenery_under_it() {
    let tables = Tables::new();
    let mut agreed = game();
    agreed.blocks[4] = Block::OPEN;
    let terms = Terms::read(&agreed, tables.files(), &ATTRIBUTES).unwrap();
    let mut fixture = Fixture::sized(32);
    fixture.players = terms.slots();
    let log = crate::classes::Class {
        present: true,
        hit_points: 1,
        tile_size: 1,
        never_in_the_way: true,
        ..crate::classes::Class::default()
    };
    let class = u16::try_from(fixture.classes.len()).unwrap();
    fixture.classes.push(log);
    let mut world = fixture.world(terms.seed);
    let lent = Lent { animals: &[], herds: &mut [], categories: &[] };
    let at = |owner, class, x, y| Placed { owner, class, x, y, facing: None };
    let placed = [at(0, class, 30.5, 30.5), at(0, class, 36.5, 36.5), at(1, 4, 30.5, 30.5)];
    world.start_agreed(&terms, &placed, lent, &[]);
    let alive = |world: &crate::world::World<'_>, x: f32| {
        world.units().iter().any(|u| u.class == class && u.alive && u.x.to_bits() == x.to_bits())
    };
    assert!(!alive(&world, 30.5), "the log under the building goes");
    assert!(alive(&world, 36.5), "the one beside it stays");
    world.step();
    assert!(!alive(&world, 30.5) && alive(&world, 36.5), "so after a tick");
    assert!(world.units().iter().any(|u| u.owner == 1 && u.alive), "the building stands");
}
