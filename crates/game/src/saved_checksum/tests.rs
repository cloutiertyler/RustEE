use super::name_checksum;
use crate::world::tests::Fixture;

/// `UWideString::GetChecksum` (1008106c): "Ab" is (65 × 2 + 98 × 3) × 2 = 848; a byte above
/// 0x7f is a negative char (`movsx`), so "\xff" is (−1 × 2) × 1; nothing for an empty name.
#[test]
fn a_name_sums_its_signed_bytes_by_place_times_its_length() {
    assert_eq!(name_checksum(b"Ab"), 848);
    assert_eq!(name_checksum(&[0xff]), 2u32.wrapping_neg());
    assert_eq!(name_checksum(b""), 0);
    let long = name_checksum(b"Player 1");
    let by_hand = b"Player 1".iter().zip(2u32..).map(|(b, p)| u32::from(*b) * p).sum::<u32>() * 8;
    assert_eq!(long, by_hand);
}

/// `EEPlayer::AddChecksum` (005568b6) with `RTSPlayer::AddChecksum` (0055fa5c): the name, the
/// unit count plus ten times the number plus the next serial, the tree's entry, the stockpile's
/// seven words and the population. Two citizens of population 1 for player 1 with 10 food and
/// 20 wood: units 2, number 1, the serial past both spawns.
#[test]
fn a_player_adds_its_name_roster_stockpile_and_population() {
    let mut fixture = Fixture::new();
    fixture.classes[2].population = 1;
    let mut world = fixture.world(5);
    world.set_stockpile(1, [0, 0, 10, 20, 0, 0, 0]);
    world.spawn(1, 2, 3.5, 6.5, None).unwrap();
    world.spawn(1, 2, 3.5, 5.5, None).unwrap();
    let tree = world.tech_tree_checksum(1);
    let serial = world.serials[1];
    assert_eq!(world.player_unit_count(1), 2, "the two citizens");
    let expected = name_checksum(b"Ab") + 2 + 10 + serial + tree + 30 + 2;
    assert_eq!(world.player_saved_checksum(1, b"Ab"), expected);
    world.set_stockpile(1, [0, 0, -40, 0, 0, 0, 0]);
    let negative = name_checksum(b"Ab").wrapping_add(2 + 10 + serial + tree + 2).wrapping_sub(40);
    assert_eq!(world.player_saved_checksum(1, b"Ab"), negative, "a debt wraps");
}

/// `EEWorld::AddChecksum` (0052e5ac): every slot's player, the count of slots ("RTSWorld"),
/// the map's nothing and the map seed ("EEWorld"); a slot with no player adds nothing.
#[test]
fn the_game_adds_its_players_their_count_and_the_seed() {
    let mut fixture = Fixture::new();
    let world = fixture.world(5);
    let names: [Option<&[u8]>; 3] = [Some(b"World"), None, Some(b"Ab")];
    let players = world.player_saved_checksum(0, b"World") + world.player_saved_checksum(2, b"Ab");
    assert_eq!(world.saved_game_checksum(&names, 1234), players + 3 + 1234);
    assert_eq!(world.saved_game_checksum(&[], 7), 7, "no players: the seed alone");
}

/// A save's checksum chunk (`FUN_0054020b`, `EEPChecksum::Save` 0053d67e) reads back as one
/// entry with an empty name and the game's word, not verbose, as every saved game of the
/// original's has it; a buffer too short is refused.
#[test]
fn a_save_writes_one_unnamed_entry_with_the_word() {
    let mut fixture = Fixture::new();
    let world = fixture.world(5);
    let names: [Option<&[u8]>; 2] = [Some(b"World"), Some(b"Ab")];
    let mut out = [0u8; 64];
    let written = world.write_saved_checksum(&names, 99, &mut out).unwrap();
    let read = scenario::small::read_checksums(&out[..written as usize]).unwrap();
    assert_eq!(read.verbose, 0);
    assert_eq!(read.count, 1, "one entry");
    let entry = read.entries().next();
    assert_eq!(entry, Some((&b""[..], world.saved_game_checksum(&names, 99))));
    assert!(world.write_saved_checksum(&names, 99, &mut out[..8]).is_err(), "too short");
}

/// `OnUnitGained` (00555ce7) adds a finished unit's class tally to `+0xb0c` and `OnUnitKilled`
/// (0055c397) takes it off: two finished units of tally 50 make 100; a foundation laid is not
/// gained, so it adds nothing; a killed unit no longer counts.
#[test]
fn the_tally_sums_the_living_finished_units() {
    let mut fixture = Fixture::new();
    fixture.classes[2].gained_tally = 50;
    let mut world = fixture.world(5);
    let first = world.spawn(1, 2, 3.5, 6.5, None).unwrap();
    world.spawn(1, 2, 3.5, 5.5, None).unwrap();
    assert_eq!(world.gained_tally(1), 100);
    assert_eq!(world.gained_tally(2), 0, "another player's");
    let site = world.spawn(1, 2, 6.5, 6.5, None).unwrap();
    world.units[crate::map::index(world.index_of(site).unwrap())].foundation = true;
    assert_eq!(world.gained_tally(1), 100, "a foundation is not gained");
    let first = world.index_of(first).unwrap();
    world.units[crate::map::index(first)].hit_points = 0;
    world.kill(first);
    assert_eq!(world.gained_tally(1), 50, "the killed unit taken off");
}
