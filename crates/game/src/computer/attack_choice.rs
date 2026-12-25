//! The attack launcher's choice of enemy (`LaunchAttacks` 0046f4ff, read in the disassembly at
//! 0046f94f..0046fc96; `notes/computer_players.md` 5.1).
//!
//! **The boxes** (`RefreshIntelligenceFile` 0047cbcc) **[sure]**: a file's box (`+0x34` top,
//! `+0x38` left, `+0x3c` right, `+0x40` bottom, tiles) starts at the observed player's list
//! head's tile and widens (`FUN_004164ef`) over every unit of the list with hit points whose
//! complex part exists, at its holder's tile when held (`+0x1d8`; a position of -10000 is the
//! floored float position instead). Path points and projectiles are such units, so a patrol
//! point outside a town stretches its owner's box. The launcher refreshes the chosen
//! enemies' files and its own before it reads them.
//!
//! **The enemy candidate** **[sure]**: the chosen enemies' files in slot order. Each whose box
//! meets ours (`FUN_00473774`, the overlap kept) has the units of the map's region cells
//! holding the overlap listed (`FUN_00469440`); when they hold a unit of the enemy's and one of
//! ours, the box's area `(top − bottom) × (right − left)` competes, the first of the largest
//! kept (a strict comparison). With none, the file whose box's centre (`FUN_0045f734`, halves
//! toward zero) is nearest our box's centre in squared tiles (`FUN_00409914`), the first of the
//! nearest. So any enemy file gives a candidate.
//!
//! **The claim** **[sure]**: for each resource type 2 to 6 in turn whose outstanding demand (the
//! resource manager's `+0x134 + 4 type`, read through the civilization manager's `+0x38`) is
//! above 0 and of whose sites our own file counts none (`+0x8c + 4 type`), each chosen enemy's
//! file counting some is kept when it is the first kept, or when it counts fewer than the kept
//! one and the type's demand is greater than the kept one's (both strict, signed). The kept file
//! and demand carry over from type to type.
//!
//! **The revenge** **[sure]**: the chosen enemy whose player dealt us the most damage (our
//! `+0xa70` by its slot, unsigned, strictly greater, above 0), the first of the most.
//!
//! **The draw** **[sure]**: one `URandom` fraction `u`, against `a` (`+0xcd8`, attribute 25's
//! first value) and `b = a +` attribute 26's first (`+0xcdc`), as integers loaded on the x87
//! (0046fbf4..0046fc96). With a claim and an enemy: the claim when `u > a`, and then the revenge
//! instead when there is one and `u > b`; else the enemy. With a claim alone, the claim. With an
//! enemy and no claim: the revenge when there is one and `u > b`; else the enemy. With neither,
//! the revenge's player, or none. By default `a` is 71 and `b` 91, so the enemy, which exists
//! whenever any chosen file does, always wins: only a scenario's Set AI Variable that lowers
//! attribute 25 below 1 lets the others through.
//!
//! The boxes are kept in the files (`computer::intelligence::File::bounds`), so our own is the one
//! our file's last refresh left (the launcher refreshes it unforced); a refresh of a list without
//! units leaves it all 0 (`ResetCounts` 0047d06b).

use crate::world::World;

/// A file's box in tiles (`+0x34..+0x40`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Box {
    top: i32,
    left: i32,
    right: i32,
    bottom: i32,
}

impl Box {
    /// `FUN_004164ef`: widened to hold `(x, y)`.
    fn widen(&mut self, (x, y): (i32, i32)) {
        self.left = self.left.min(x);
        self.right = self.right.max(x);
        self.bottom = self.bottom.min(y);
        self.top = self.top.max(y);
        assert!(self.left <= x && x <= self.right, "holds the column");
        assert!(self.bottom <= y && y <= self.top, "holds the row");
    }

    /// `FUN_00473774`: the overlap with `other`, none when they do not meet.
    fn overlap(&self, other: &Box) -> Option<Box> {
        let apart = other.right < self.left
            || self.right < other.left
            || other.top < self.bottom
            || self.top < other.bottom;
        if apart {
            return None;
        }
        let overlap = Box {
            top: self.top.min(other.top),
            left: self.left.max(other.left),
            right: self.right.min(other.right),
            bottom: self.bottom.max(other.bottom),
        };
        assert!(overlap.left <= overlap.right, "a box");
        assert!(overlap.bottom <= overlap.top, "a box");
        Some(overlap)
    }

    /// `FUN_0045f734`: the centre, each half rounded toward zero.
    fn centre(&self) -> (i32, i32) {
        let centre =
            ((self.right - self.left) / 2 + self.left, (self.top - self.bottom) / 2 + self.bottom);
        assert!(self.left <= centre.0 && centre.0 <= self.right, "inside");
        assert!(self.bottom <= centre.1 && centre.1 <= self.top, "inside");
        centre
    }
}

/// A held unit's own tile on either axis (`+0x1c`, `+0x20`; 00628f47).
const OFF_MAP: i32 = -10_000;

/// Where a unit of the list counts: its holder's tile when held (a garrison's citizens are gone
/// as they enter, so only a carrier holds anyone), else its own. A trigger's group is sent to its
/// target's by the same rule (005abc82).
pub(crate) fn position(world: &World<'_>, unit: &crate::units::Unit) -> (i32, i32) {
    let holder = match (unit.held, unit.ferry) {
        (true, crate::transport::Ferry::Carried { transport }) => world.unit(transport),
        _ => None,
    };
    let at = world.anchor(holder.unwrap_or(unit));
    let point = (i32::try_from(at.0).unwrap_or(i32::MAX), i32::try_from(at.1).unwrap_or(i32::MAX));
    assert!(point.0 >= 0 && point.1 >= 0, "a tile");
    point
}

/// The path point or projectile `id` of a list: whether it has hit points, and its tile; none
/// for one deleted, or for the old unit a rebuilt one leaves till the tick's end **[port]**.
fn listed_position(world: &World<'_>, id: u32) -> Option<(bool, (i32, i32))> {
    assert!(crate::units::names_unit(id), "an id of the list");
    let found = if let Some(point) = world.path_point(id) {
        (!point.killed, (i32::from(point.tile.0), i32::from(point.tile.1)))
    } else {
        let (_, hit_points, tile) = world.projectile_listed(id)?;
        (hit_points > 0, tile)
    };
    assert!(found.1.0 >= 0 && found.1.1 >= 0, "a tile");
    Some(found)
}

/// `player`'s box as a refresh measures it (`FUN_0047cbcc`), `[top, left, right, bottom]`: all 0
/// (0047d06b) for a list without units, else from the head's own tile, off the map when it is
/// held (0047cc25..0047cc3a), widened over every unit, its path points and projectiles with
/// them (0047cc53 asks only for hit points and the complex part, which both have).
pub(super) fn measured_bounds(world: &World<'_>, player: u8) -> [i32; 4] {
    let units = world.units();
    let mut area: Option<Box> = None;
    for node in world.owner_nodes(player) {
        let (counts, at, seed) = if let Some(point) = world.listed_point(node) {
            let Some((counts, at)) = listed_position(world, point.id) else { continue };
            (counts, at, at)
        } else {
            let unit = &units[crate::map::index(node)];
            let at = position(world, unit);
            let seed = if unit.held { (OFF_MAP, OFF_MAP) } else { at };
            (unit.alive && unit.hit_points > 0, at, seed)
        };
        let (x, y) = seed;
        let held = area.get_or_insert(Box { top: y, left: x, right: x, bottom: y });
        if counts {
            held.widen(at);
        }
    }
    let Some(area) = area else { return [0; 4] };
    assert!(area.left <= area.right, "a box's columns");
    assert!(area.bottom <= area.top, "a box's rows");
    [area.top, area.left, area.right, area.bottom]
}

/// `observer`'s file box on `observed`, as its last refresh left it.
fn file_box(world: &World<'_>, observer: u8, observed: u8) -> Box {
    let [top, left, right, bottom] = super::intelligence::file(world, observer, observed).bounds;
    let area = Box { top, left, right, bottom };
    assert!(usize::from(observer) < crate::world::PLAYER_COUNT_MAX, "a player slot");
    assert!(usize::from(observed) < crate::world::PLAYER_COUNT_MAX, "a player slot");
    area
}

/// Whether the map's region cells holding `area` (`FUN_00469440`: its corners divided by 3, the
/// low corner held at 0) list a unit of `owner`: a building in any cell its footprint touches,
/// though its anchor tile lies outside the box, and a dead unit until it is deleted, for the
/// loop at 0046fa0b counts owners alone.
fn listed_in_cells(world: &World<'_>, area: &Box, owner: u8) -> bool {
    assert!(area.left <= area.right && area.bottom <= area.top, "a box");
    assert!(usize::from(owner) < crate::world::PLAYER_COUNT_MAX, "a player slot");
    let (low, high) = ((area.left, area.bottom), (area.right, area.top));
    world.any_in_region_cells(low, high, |unit| unit.owner == owner)
}

/// The enemy candidate's player (`LaunchAttacks` 0046f4ff) among `chosen` (a bit per slot):
/// the largest box shared with ours, else the nearest box, the boxes as the files hold them;
/// none only with nobody chosen.
pub(super) fn enemy_candidate(world: &World<'_>, player: u8, chosen: u32) -> Option<u8> {
    let ours = file_box(world, player, player);
    let enemies = || (1..world.player_count()).filter(move |o| chosen >> o & 1 == 1);
    let mut shared: Option<(u8, i32)> = None;
    for enemy in enemies() {
        let theirs = file_box(world, player, enemy);
        let Some(overlap) = ours.overlap(&theirs) else { continue };
        if !listed_in_cells(world, &overlap, enemy) || !listed_in_cells(world, &overlap, player) {
            continue;
        }
        let area = (theirs.top - theirs.bottom).wrapping_mul(theirs.right - theirs.left);
        if shared.is_none_or(|(_, best)| area > best) {
            shared = Some((enemy, area));
        }
    }
    if let Some((enemy, _)) = shared {
        assert!(chosen >> enemy & 1 == 1, "one of the chosen");
        return Some(enemy);
    }
    let here = ours.centre();
    let mut nearest: Option<(u8, i32)> = None;
    for enemy in enemies() {
        let theirs = file_box(world, player, enemy);
        let there = theirs.centre();
        let (dx, dy) = (there.0 - here.0, there.1 - here.1);
        let squared = dx.wrapping_mul(dx).wrapping_add(dy.wrapping_mul(dy));
        if nearest.is_none_or(|(_, best)| squared < best) {
            nearest = Some((enemy, squared));
        }
    }
    assert!(nearest.is_none_or(|(e, _)| chosen >> e & 1 == 1), "one of the chosen");
    assert!(player != 0, "the world does not attack");
    nearest.map(|(enemy, _)| enemy)
}

/// The claim candidate's player (`LaunchAttacks` 0046f4ff at 0046fae0..0046fb95) among `chosen`
/// (a bit per slot, in slot order), from our outstanding `demand` by stockpile slot.
pub(super) fn claim_candidate(
    world: &World<'_>,
    player: u8,
    chosen: u32,
    demand: &[i64; crate::world::STOCKPILE_SLOTS],
) -> Option<u8> {
    use super::intelligence::{SITE_TYPE_FIRST, SITE_TYPES, file};
    let ours = file(world, player, player).sites;
    let first = usize::try_from(SITE_TYPE_FIRST).expect("a slot");
    let mut kept: Option<(u8, u32)> = None;
    let mut kept_need = 0i64;
    for site in 0..SITE_TYPES {
        let need = demand[first + site];
        if need <= 0 || ours[site] != 0 {
            continue;
        }
        for enemy in (1..world.player_count()).filter(|o| chosen >> o & 1 == 1) {
            let count = file(world, player, enemy).sites[site];
            if count == 0 {
                continue;
            }
            if kept.is_none_or(|(_, least)| count < least && kept_need < need) {
                kept = Some((enemy, count));
                kept_need = need;
            }
        }
    }
    assert!(kept.is_none_or(|(e, _)| chosen >> e & 1 == 1), "one of the chosen");
    assert!(kept.is_none() || kept_need > 0, "a resource we need");
    kept.map(|(enemy, _)| enemy)
}

/// The revenge candidate's player (0046fb9b..0046fbf2): of `chosen`, the one whose units dealt
/// ours the most damage, above 0, the first of the most.
pub(super) fn revenge_candidate(world: &World<'_>, player: u8, chosen: u32) -> Option<u8> {
    let mut kept: Option<(u8, u32)> = None;
    for enemy in (1..world.player_count()).filter(|o| chosen >> o & 1 == 1) {
        // The tally is read as unsigned, as the original's `jbe` compares it.
        let dealt = u32::from_ne_bytes(world.damage_dealt(player, enemy).to_ne_bytes());
        if dealt != 0 && kept.is_none_or(|(_, most)| dealt > most) {
            kept = Some((enemy, dealt));
        }
    }
    assert!(kept.is_none_or(|(e, _)| chosen >> e & 1 == 1), "one of the chosen");
    assert!(kept.is_none_or(|(_, d)| d > 0), "some damage");
    kept.map(|(enemy, _)| enemy)
}

/// The candidates as `(enemy, claim, revenge)`.
pub(super) type Candidates = (Option<u8>, Option<u8>, Option<u8>);

/// The draw's choice among the candidates (0046fc19..0046fc96): `fraction` against
/// `a` (attribute 25's first value) and `b` (`a` plus attribute 26's first), compared on the x87
/// as the integers they are. The draw is compared as `URandom::Generate` leaves it, unstored
/// (`fld st(1)` of it at 0046fc2f and after); against integer bounds that answers as the stored
/// draw would, since storing never carries a fraction across a whole number but to 1.0.
pub(super) fn choose(
    (enemy, claim, revenge): Candidates,
    fraction: f64,
    (a, b): (i32, i32),
) -> Option<u8> {
    let u = fraction;
    let (past_a, past_b) = (u > f64::from(a), u > f64::from(b));
    let chosen = match (claim, enemy) {
        (Some(claim), Some(enemy)) => match revenge {
            Some(revenge) if past_a && past_b => Some(revenge),
            _ if past_a => Some(claim),
            _ => Some(enemy),
        },
        (Some(claim), None) => Some(claim),
        (None, Some(enemy)) => match revenge {
            Some(revenge) if past_b => Some(revenge),
            _ => Some(enemy),
        },
        (None, None) => revenge,
    };
    assert!(chosen.is_some() || (enemy, claim, revenge) == (None, None, None), "one if any");
    assert!((0.0..1.0).contains(&fraction), "a fraction");
    chosen
}

#[cfg(test)]
mod tests {
    use super::{Box, choose, claim_candidate, enemy_candidate, revenge_candidate};
    use crate::world::tests::Fixture;

    /// `FUN_004164ef`, `FUN_00473774` and `FUN_0045f734`: a box widened by two points, its
    /// overlap with another (none when apart, an edge shared counting), and its centre halved
    /// toward zero.
    #[test]
    fn boxes_widen_overlap_and_centre() {
        let mut area = Box { top: 5, left: 5, right: 5, bottom: 5 };
        area.widen((2, 9));
        area.widen((8, 4));
        assert_eq!(area, Box { top: 9, left: 2, right: 8, bottom: 4 });
        let other = Box { top: 12, left: 8, right: 20, bottom: 9 };
        assert_eq!(area.overlap(&other), Some(Box { top: 9, left: 8, right: 8, bottom: 9 }));
        let apart = Box { top: 12, left: 9, right: 20, bottom: 10 };
        assert_eq!(area.overlap(&apart), None, "apart");
        assert_eq!(area.centre(), (5, 6));
    }

    /// The enemy candidate: our soldiers at (30, 30) and (34, 30); player 2's at (31, 30) and
    /// (44, 40), whose box meets ours with both sides' units in it; player 3's at (36, 36),
    /// nearer but apart. The shared box wins: player 2. With player 2 not chosen, nothing is
    /// shared, so the nearest box's player: 3. With nobody chosen, none.
    #[test]
    fn the_shared_box_then_the_nearest() {
        let mut fixture = Fixture::sized(32);
        fixture.players = 4;
        let mut world = fixture.world(7);
        for x in [30.5, 34.5] {
            world.spawn(1, 1, x, 30.5, None).unwrap();
        }
        world.spawn(2, 1, 31.5, 30.5, None).unwrap();
        world.spawn(2, 1, 44.5, 40.5, None).unwrap();
        world.spawn(3, 1, 36.5, 36.5, None).unwrap();
        for observed in 1..4 {
            crate::computer::intelligence::refresh(
                &mut world,
                (1.0, 1.0),
                (1, observed),
                0,
                (true, false),
            );
        }
        assert_eq!(enemy_candidate(&world, 1, 1 << 2 | 1 << 3), Some(2), "the shared box");
        assert_eq!(enemy_candidate(&world, 1, 1 << 3), Some(3), "the nearest");
        assert_eq!(enemy_candidate(&world, 1, 0), None, "nobody chosen");
    }

    /// A building counts in every region cell its footprint touches (006368f4), whatever its
    /// anchor's tile (mixed game 321, tick 8,831): the box shared with player 2 starts at tile
    /// 31, our centre stands on tiles 29 to 31, its anchor a cell away. Before it stands the
    /// shared box holds none of ours, so the nearer player 3 is the enemy; after it, player 2.
    #[test]
    fn a_building_reaching_into_the_shared_box_counts() {
        let mut fixture = Fixture::sized(32);
        fixture.players = 4;
        assert_eq!(fixture.classes[4].tile_size, 3, "three tiles wide");
        let mut world = fixture.world(7);
        world.spawn(2, 1, 36.5, 36.5, None).unwrap();
        world.intelligence[1][1].bounds = [40, 30, 40, 30];
        world.intelligence[1][2].bounds = [60, 31, 60, 31];
        world.intelligence[1][3].bounds = [45, 41, 45, 41];
        let chosen = 1 << 2 | 1 << 3;
        assert_eq!(enemy_candidate(&world, 1, chosen), Some(3), "none of ours: the nearest");
        let id = world.spawn(1, 4, 30.5, 30.5, None).unwrap();
        let slot = world.index_of(id).unwrap();
        assert_eq!(world.footprint_cells(slot), ((9, 10), (9, 10)), "over two cells a side");
        assert_eq!(enemy_candidate(&world, 1, chosen), Some(2), "the shared box");
    }

    /// A player's box: all 0 with no unit; round its units; and, with the head of its list
    /// aboard a transport, from the head's tile off the map to the transport's and the rest's.
    #[test]
    fn a_held_head_stretches_the_box() {
        let mut fixture = Fixture::sized(32);
        fixture.players = 3;
        let mut world = fixture.world(7);
        assert_eq!(super::measured_bounds(&world, 1), [0; 4], "nobody");
        let first = world.spawn(1, 1, 30.5, 31.5, None).unwrap();
        let second = world.spawn(1, 1, 34.5, 33.5, None).unwrap();
        assert_eq!(super::measured_bounds(&world, 1), [33, 30, 34, 31], "round the two");
        let head = world.owner_list(1).next().unwrap();
        let id = world.units()[crate::map::index(head)].id;
        let other = if id == first { second } else { first };
        let rider = world.unit_mut(head);
        rider.held = true;
        rider.ferry = crate::transport::Ferry::Carried { transport: other };
        let (x, y) = world.unit(other).unwrap().tile();
        let (x, y) = (i32::try_from(x).unwrap(), i32::try_from(y).unwrap());
        assert_eq!(super::measured_bounds(&world, 1), [y, -10_000, x, -10_000], "from the head");
    }

    /// The draw (0046fc19..0046fc96) at the default `a` 71 and `b` 91: the enemy whenever it
    /// exists; at `a` 0 and `b` 0 (a Set AI Variable), a fraction above both: the claim with an
    /// enemy and no revenge, the revenge with all three or with an enemy and no claim; at a
    /// fraction of 0, not above `a`, the enemy. A claim alone wins; with neither, the revenge.
    #[test]
    fn the_draw_chooses_as_read() {
        let all = (Some(2), Some(3), Some(4));
        assert_eq!(choose(all, 0.99, (71, 91)), Some(2), "the enemy by default");
        assert_eq!(choose(all, 0.5, (0, 0)), Some(4), "past both: the revenge");
        assert_eq!(choose(all, 0.5, (0, 1)), Some(3), "past a only: the claim");
        assert_eq!(choose(all, 0.0, (0, 0)), Some(2), "not past a: the enemy");
        assert_eq!(choose((Some(2), Some(3), None), 0.5, (0, 0)), Some(3), "the claim");
        assert_eq!(choose((Some(2), None, Some(4)), 0.5, (0, 0)), Some(4), "the revenge");
        assert_eq!(choose((Some(2), None, Some(4)), 0.5, (0, 1)), Some(2), "not past b");
        assert_eq!(choose((None, Some(3), Some(4)), 0.5, (71, 91)), Some(3), "a claim alone");
        assert_eq!(choose((None, None, Some(4)), 0.5, (71, 91)), Some(4), "the revenge alone");
        assert_eq!(choose((None, None, None), 0.5, (0, 0)), None, "nobody");
    }

    /// The claim: we need wood (demand 50) and stone (demand 80) and gather neither. Player 2's
    /// file counts 3 wood sites and 1 stone, player 3's 2 wood. Wood first: player 2 (the
    /// first), then player 3 is kept for fewer sites but not for a greater demand, so player 2
    /// stays; stone: player 2's 1 site is fewer and 80 is more than 50, so player 2. With our
    /// own wood counted and stone's demand gone, wood is skipped and nothing is claimed. The
    /// revenge: player 3 dealt us 5, player 2 nothing, so player 3; then player 2 dealt more.
    #[test]
    fn the_claim_and_the_revenge() {
        let mut fixture = Fixture::sized(32);
        fixture.players = 4;
        let mut world = fixture.world(7);
        let chosen = 1 << 2 | 1 << 3;
        world.intelligence[1][2].sites = [0, 3, 1, 0, 0];
        world.intelligence[1][3].sites = [0, 2, 0, 0, 0];
        let mut demand = [0i64; crate::world::STOCKPILE_SLOTS];
        demand[3] = 50;
        demand[4] = 80;
        assert_eq!(claim_candidate(&world, 1, chosen, &demand), Some(2), "wood then stone");
        demand[4] = 0;
        world.intelligence[1][2].sites = [0, 3, 0, 0, 0];
        assert_eq!(claim_candidate(&world, 1, chosen, &demand), Some(2), "the first for wood");
        world.intelligence[1][1].sites = [0, 1, 0, 0, 0];
        assert_eq!(claim_candidate(&world, 1, chosen, &demand), None, "we gather wood");
        assert_eq!(revenge_candidate(&world, 1, chosen), None, "no damage yet");
        world.tally_damage(1, 3, 5);
        assert_eq!(revenge_candidate(&world, 1, chosen), Some(3), "the only one");
        world.tally_damage(1, 2, 6);
        assert_eq!(revenge_candidate(&world, 1, chosen), Some(2), "the most");
        assert_eq!(revenge_candidate(&world, 1, 1 << 3), Some(3), "of the chosen");
    }
}
