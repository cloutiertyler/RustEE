//! Placing a building from the command panel (`notes/command_panel.md` 3.3): the ghost that
//! follows the cursor, centred on the tile under it, the test that every tile of its footprint
//! is placeable, and the corner the build order names.
//!
//! The original's placement mode (`BuildingModeMouse_00658c60`) moves a ghost of the object
//! (`EEGhostUnit`, made by `ShowPlacementGhost_005f4608`) to the tile under the mouse each frame
//! (`FUN_005f4dda`), tests each tile of its footprint (`FUN_005f4189`, `EECanPlace`) into the
//! ghost's placeable flag (`+0x330`), and on a click with the flag set sends `EEMBuildUnit` at
//! the ghost's tile less half the footprint (`PlaceBuildingAtPoint_004017e3`); a click on a site
//! that is not placeable does nothing and the mode stays.
//!
//! Each ghost is drawn after the units (`DrawPlayerOverlays_0050a4a1`): its model whole, under a
//! red fog where it may not stand ([`BLOCKED_TINT`]), and, for a building, its footprint's edge
//! on the ground in green dashes marching along it, with red ones round the tiles that keep it
//! from standing there ([`Footprint`]).

use game::world::World;

/// The footprint's edge and its blocked tiles' (`00912cb8`, `00912ca8`).
const EDGE: u32 = 0x0000_ff00;
const BLOCKED: u32 = 0x00ff_0000;
/// The fog a ghost that may not stand where it is wears, at the units' tint strength
/// (`view::model::tint_fog`: the same 500 and 0.6).
pub const BLOCKED_TINT: [f32; 3] = [1.0, 0.0, 0.0];
/// How often the lines' texture (`DottedLine`) repeats along a tile's edge (`_DAT_00825ac4`),
/// and where its eight texels change between whole and dim: two dashes a repeat.
const REPEATS: u16 = 3;
const CHANGES: [(f32, bool); 5] =
    [(0.0, true), (0.125, false), (0.375, true), (0.625, false), (0.875, true)];
/// A dim texel of it, 0x59 of 255, over which the line's colour is multiplied.
const DIM: u32 = 0x59;
/// The largest footprint's side.
const SIDE_MAX: u16 = 16;

/// The ghost of a building being placed: its class, the tile under the cursor, the footprint's
/// low corner and side, and whether every tile of it is placeable.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ghost {
    pub class: u16,
    pub tile: (u16, u16),
    pub corner: (u16, u16),
    pub size: u16,
    pub clear: bool,
    /// The yaw it is drawn at: an Airport's turns to its runway.
    pub yaw: f32,
    /// The world's tick when `clear` was found: the test runs again when it moves on.
    pub tick: u32,
}

impl Ghost {
    /// Where the building stands: the centre of its footprint, as the foundation is spawned.
    pub fn centre(&self) -> (f32, f32) {
        let half = f32::from(self.size) * 0.5;
        let centre = (f32::from(self.corner.0) + half, f32::from(self.corner.1) + half);
        assert!(self.size >= 1 && self.size <= 16, "a bounded footprint");
        assert!(centre.0 > f32::from(self.corner.0) && centre.1 > f32::from(self.corner.1));
        centre
    }
}

/// The footprint's low corner for a building of side `size` centred on `tile`: the tile less
/// half the footprint, rounded down (`PlaceBuildingAtPoint_004017e3` takes `size × 0.5` for an
/// even side and `size × 0.5 − 0.5` for an odd one); `None` off the low edges of the map.
pub fn corner(tile: (u16, u16), size: u32) -> Option<(u16, u16)> {
    assert!((1..=16).contains(&size), "a bounded footprint");
    let half = u16::try_from(size / 2).expect("small");
    let found = (tile.0.checked_sub(half)?, tile.1.checked_sub(half)?);
    assert!(found.0 <= tile.0 && found.1 <= tile.1, "below the tile");
    assert!(tile.0 - found.0 < 8 && tile.1 - found.1 < 8, "half a footprint at most");
    Some(found)
}

/// Whether a building of `class` may stand with its footprint's low corner at `corner` for
/// `player`: the ghost (`FUN_005f4189`) asks the placement test of every footprint tile
/// (`FUN_00638d4f`, outside the editor `FUN_00638d96` with the unchecked and ordered flags
/// clear; `game::placement_test`), so the player's own and allied units that can move, and
/// others' units under way, will move aside, and the site must be explored, on the selection's
/// area, flat and of a class the building enters.
pub fn site_clear(world: &World<'_>, player: u8, class: u16, corner: (u16, u16)) -> bool {
    let Some(kind) = world.class(class) else { return false };
    let size = i32::try_from(kind.tile_size.clamp(1, 16)).expect("at most 16");
    let placer = world.placer(Some(player), false);
    let at = (i32::from(corner.0), i32::from(corner.1));
    let clear = world.can_place_rect(&placer, class, at, (size, size));
    assert!(placer.player == Some(player), "the person places");
    assert!(size >= 1, "a footprint");
    clear
}

/// The Volcano's tech, the one power whose object goes under the cursor
/// (`EEUIFMainGame::BeginCast` 0064f9c3 asks for 0x3f9).
const VOLCANO: i32 = 0x3f9;

/// The class whose ghost `aim` puts under the cursor: the building being placed, or the
/// Volcano's object (its calamity class's `+0x44`); none for any other aim.
pub fn ghost_class(world: &World<'_>, aim: crate::panel::Aim) -> Option<u16> {
    use crate::panel::Aim;
    let class = match aim {
        Aim::Build { class, .. } => class,
        Aim::Cast { tech: VOLCANO, .. } => {
            let techs = world.techs();
            let at = techs.binary_search_by_key(&VOLCANO, |t| t.id).ok()?;
            let calamity = world.calamity_class(u8::try_from(techs[at].calamity).ok()?)?;
            u16::try_from(calamity.object).ok()?
        }
        _ => return None,
    };
    assert!(!matches!(aim, Aim::Wall { .. }), "a wall has ghosts of its own");
    world.class(class).map(|_| class)
}

/// The ghost of a building of `class` with the cursor on `tile`, reusing `last`'s test while
/// the tile and the tick are the same; `None` off the map's low edges or for a class the rules
/// lack.
pub fn ghost(
    world: &World<'_>,
    player: u8,
    class: u16,
    tile: (u16, u16),
    last: Option<Ghost>,
) -> Option<Ghost> {
    let size = world.class(class)?.tile_size.clamp(1, 16);
    let tick = world.tick();
    if let Some(kept) = last.filter(|g| g.class == class && g.tile == tile && g.tick == tick) {
        return Some(kept);
    }
    let corner = corner(tile, size)?;
    // An Airport whose runway has a piece that may not stand there is not placeable.
    let (beside, yaw) = world.placed_with(class, tile);
    // The Volcano's object takes the cast's test and a dock wants a shore (`game::ghost_sites`).
    let own = if class == game::ghost_sites::VOLCANO_OBJECT {
        world.volcano_ghost_fits(player, corner)
    } else {
        site_clear(world, player, class, corner)
            && world.shore_ghost_fits(class, (i32::from(tile.0), i32::from(tile.1)))
    };
    let clear = own
        && beside.filter(|b| b.needed).is_none_or(|b| {
            (0..b.count).all(|n| piece_clear(world, player, (&b, n)).is_some_and(|(_, ok)| ok))
        });
    let size = u16::try_from(size).expect("at most 16");
    let made = Ghost { class, tile, corner, size, clear, yaw, tick };
    assert!(made.corner.0 <= tile.0 && made.corner.1 <= tile.1, "the tile lies in it");
    assert!(made.tile.0 < made.corner.0 + made.size, "the cursor's tile is covered");
    Some(made)
}

/// Where ghost `n` of those shown besides a building's stands, the centre of its footprint, and
/// whether `player` may place one there; `None` with its tile or its footprint off the map's low
/// edges, or past the others.
fn piece_clear(
    world: &World<'_>,
    player: u8,
    (beside, n): (&game::placed_with::Beside, u32),
) -> Option<((f32, f32), bool)> {
    assert!(n < beside.count, "one of the ghosts");
    let at = beside.tiles[usize::try_from(n).expect("eight at most")];
    let tile = (u16::try_from(at.0).ok()?, u16::try_from(at.1).ok()?);
    let side = world.map().side();
    if u32::from(tile.0) >= side || u32::from(tile.1) >= side {
        return None;
    }
    let size = world.class(beside.class)?.tile_size.clamp(1, 16);
    let low = corner(tile, size)?;
    let half = f32::from(u16::try_from(size).expect("at most 16")) * 0.5;
    let centre = (f32::from(low.0) + half, f32::from(low.1) + half);
    assert!(centre.0 > f32::from(low.0) && centre.1 > f32::from(low.1), "inside its footprint");
    Some((centre, site_clear(world, player, beside.class, low)))
}

/// The ghosts shown besides `ghost` (`game::placed_with`: an Airport's runway pieces, a
/// granary's farms): their class, the centres of their footprints and whether each may stand
/// there, those off the map left out.
pub fn besides(world: &World<'_>, player: u8, ghost: &Ghost) -> Vec<(u16, (f32, f32), bool)> {
    let (Some(beside), _) = world.placed_with(ghost.class, ghost.tile) else { return Vec::new() };
    let found: Vec<_> = (0..beside.count)
        .filter_map(|n| piece_clear(world, player, (&beside, n)))
        .map(|(centre, clear)| (beside.class, centre, clear))
        .collect();
    assert!(found.len() <= game::placed_with::GHOSTS_MAX, "a bounded list");
    assert!(found.iter().all(|(class, ..)| *class != ghost.class), "never the building itself");
    found
}

/// A ghost's footprint on the ground: its low corner, its side, and the tiles that fail the
/// placement test, a bit a row (`y`) in each column (`x`) from the corner (the render record's
/// `+0x388`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Footprint {
    pub corner: (u16, u16),
    pub size: u16,
    pub blocked: [u16; SIDE_MAX as usize],
}

/// A tile's edge, from its low end, and whether it goes round blocked tiles.
type Edge = ([(u16, u16); 2], bool);

impl Footprint {
    /// Of a building of `class` for `player` at `corner`; `None` for what is not a building,
    /// which shows none (class slot 21).
    fn of(world: &World<'_>, player: u8, class: u16, corner: (u16, u16)) -> Option<Footprint> {
        let kind = world.class(class).filter(|c| game::units::is_building(c))?;
        let size = u16::try_from(kind.tile_size.clamp(1, SIDE_MAX.into())).expect("bounded");
        let placer = world.placer(Some(player), false);
        let mut blocked = [0u16; SIDE_MAX as usize];
        for (x, column) in (0u16..size).zip(&mut blocked) {
            for y in 0..size {
                let at = (i32::from(corner.0 + x), i32::from(corner.1 + y));
                *column |= u16::from(!world.can_place(&placer, class, at, false)) << y;
            }
        }
        assert!((1..=SIDE_MAX).contains(&size), "a bounded footprint");
        assert!(blocked[usize::from(size)..].iter().all(|c| *c == 0), "its own tiles alone");
        Some(Footprint { corner, size, blocked })
    }

    /// Whether the tile at `(x, y)` from the corner is blocked; none past the footprint is.
    fn blocks(&self, x: i32, y: i32) -> bool {
        let (Ok(x), Ok(y)) = (usize::try_from(x), u32::try_from(y)) else { return false };
        let blocked = y < 16 && self.blocked.get(x).is_some_and(|c| c >> y & 1 == 1);
        assert!(!blocked || x < usize::from(self.size), "a tile of it");
        assert!(!blocked || y < u32::from(self.size), "in both ways");
        blocked
    }

    /// Its lines in their order: every tile's edge on the outside, then each edge with a
    /// blocked tile on one side of it alone (the original toggles a tile's four edges, so those
    /// between two blocked tiles go).
    fn edges(&self) -> Vec<Edge> {
        let mut found = Vec::new();
        for blocked in [false, true] {
            for (step, across) in (0..=self.size).flat_map(|a| (0..self.size).map(move |b| (b, a)))
            {
                let (s, a) = (i32::from(step), i32::from(across));
                let outside = across == 0 || across == self.size;
                // Along x at the row `across`, then along y at the column `across`.
                let ways = [
                    (
                        (step, across),
                        (step + 1, across),
                        self.blocks(s, a - 1) != self.blocks(s, a),
                    ),
                    (
                        (across, step),
                        (across, step + 1),
                        self.blocks(a - 1, s) != self.blocks(a, s),
                    ),
                ];
                for (from, to, divides) in ways {
                    if if blocked { divides } else { outside } {
                        let at = |p: (u16, u16)| (self.corner.0 + p.0, self.corner.1 + p.1);
                        found.push(([at(from), at(to)], blocked));
                    }
                }
            }
        }
        assert!(found.len() >= usize::from(self.size) * 4, "the outside at least");
        assert!(found.iter().all(|([a, b], _)| a.0 + a.1 + 1 == b.0 + b.1), "each a tile long");
        found
    }
}

/// The footprints of `ghost` and of those shown besides it.
pub fn footprints(world: &World<'_>, player: u8, ghost: &Ghost) -> Vec<Footprint> {
    let mut found: Vec<Footprint> =
        Footprint::of(world, player, ghost.class, ghost.corner).into_iter().collect();
    if let (Some(beside), _) = world.placed_with(ghost.class, ghost.tile) {
        let tiles = beside.tiles.iter().take(usize::try_from(beside.count).expect("a few"));
        let side = world.class(beside.class).map_or(1, |c| c.tile_size.clamp(1, 16));
        found.extend(tiles.filter_map(|at| {
            let tile = (u16::try_from(at.0).ok()?, u16::try_from(at.1).ok()?);
            Footprint::of(world, player, beside.class, corner(tile, side)?)
        }));
    }
    assert!(found.len() <= 1 + game::placed_with::GHOSTS_MAX, "the ghosts'");
    assert!(found.iter().all(|f| f.size >= 1), "each of some tiles");
    found
}

/// The dashes of one tile's edge at marching phase `phase`: each a stretch of it, as shares
/// from its low end, and whether the texture is whole there or dim.
fn dashes(phase: f32) -> impl Iterator<Item = ((f32, f32), bool)> {
    assert!((0.0..=1.0).contains(&phase), "a phase");
    assert!(CHANGES[0].0 == 0.0, "the texture from its start");
    (0..=REPEATS).flat_map(move |repeat| {
        (0..CHANGES.len()).filter_map(move |at| {
            let share =
                |u: f32| ((f32::from(repeat) + u - phase) / f32::from(REPEATS)).clamp(0.0, 1.0);
            let next = CHANGES.get(at + 1).map_or(1.0, |c| c.0);
            let (from, to) = (share(CHANGES[at].0), share(next));
            (from < to).then_some(((from, to), CHANGES[at].1))
        })
    })
}

/// Draws `footprint` on the ground, its lines marching at `phase`. Returns the pixels drawn.
pub fn draw_footprint(
    footprint: &Footprint,
    world: &World<'_>,
    (camera, size, phase): (&view::scene::Camera, (u32, u32), f32),
    pixels: &mut view::interface::Canvas<'_>,
) -> u32 {
    let ground = |(x, y): (u16, u16)| {
        let height = world.map().vertex_height(x.into(), y.into()).unwrap_or(0.0);
        [f32::from(x), f32::from(y), height]
    };
    let (mut drawn, edges) = (0, footprint.edges());
    for ([from, to], blocked) in &edges {
        let (from, to) = (ground(*from), ground(*to));
        let project = |share: f32| {
            let point = [0, 1, 2].map(|k| from[k] + (to[k] - from[k]) * share);
            camera.project(point, size.0, size.1)
        };
        let colour = if *blocked { BLOCKED } else { EDGE };
        for ((start, end), whole) in dashes(phase) {
            let shade = if whole { colour } else { colour / 255 * DIM };
            if let (Some(a), Some(b)) = (project(start), project(end)) {
                drawn += crate::select::line(pixels, size, (a, b), shade);
            }
        }
    }
    assert!(edges.len() <= 4 * 16 * 17 + 4 * 16, "a bounded footprint");
    assert!(drawn == 0 || !edges.is_empty(), "lines drawn");
    drawn
}

#[cfg(test)]
mod tests {
    /// The footprint centres on the cursor's tile as `PlaceBuildingAtPoint_004017e3` shifts the
    /// point: a one-tile building at the tile itself, two and three tiles one back, four two
    /// back; none off the low edge.
    #[test]
    fn the_footprint_centres_on_the_cursor() {
        assert_eq!(super::corner((10, 20), 1), Some((10, 20)));
        assert_eq!(super::corner((10, 20), 2), Some((9, 19)));
        assert_eq!(super::corner((10, 20), 3), Some((9, 19)));
        assert_eq!(super::corner((10, 20), 4), Some((8, 18)));
        assert_eq!(super::corner((0, 5), 3), None, "off the map's edge");
        let ghost = super::Ghost {
            class: 1,
            tile: (10, 20),
            corner: (9, 19),
            size: 3,
            clear: true,
            yaw: 0.0,
            tick: 0,
        };
        assert_eq!(ghost.centre(), (10.5, 20.5), "the cursor's tile's centre");
    }

    /// A clear footprint of two tiles shows its eight outer edges alone. With one tile
    /// blocked, that tile's four follow; with two beside each other, the edge between them goes.
    #[test]
    fn a_footprint_marks_its_blocked_tiles() {
        let clear = super::Footprint { corner: (4, 6), size: 2, blocked: [0; 16] };
        let edges = clear.edges();
        assert_eq!(edges.len(), 8, "the outside");
        assert!(edges.iter().all(|(_, blocked)| !blocked), "green alone");
        assert!(edges.contains(&([(4, 6), (5, 6)], false)), "from its corner");
        assert!(edges.contains(&([(6, 7), (6, 8)], false)), "to its far side");
        let mut one = clear;
        one.blocked[0] = 1;
        let red: Vec<_> = one.edges().into_iter().filter(|e| e.1).map(|e| e.0).collect();
        assert_eq!(red.len(), 4, "a tile's edges");
        assert!(red.contains(&[(5, 6), (5, 7)]) && red.contains(&[(4, 7), (5, 7)]));
        one.blocked[1] = 1;
        let red: Vec<_> = one.edges().into_iter().filter(|e| e.1).map(|e| e.0).collect();
        assert_eq!(red.len(), 6, "two tiles' outline");
        assert!(!red.contains(&[(5, 6), (5, 7)]), "nothing between them");
    }

    /// The dashes cover a tile's edge once, six dim ones of it at the start of the march, and
    /// move toward the edge's low end as the phase grows.
    #[test]
    fn the_dashes_march() {
        for phase in [0.0f32, 0.25, 0.9] {
            let made: Vec<_> = super::dashes(phase).collect();
            assert_eq!(made[0].0.0, 0.0);
            assert!((made.last().unwrap().0.1 - 1.0).abs() < 1.0e-6, "to the end");
            assert!(made.windows(2).all(|w| (w[0].0.1 - w[1].0.0).abs() < 1.0e-6), "no gap");
        }
        let dim = |phase| super::dashes(phase).filter(|d| !d.1).map(|d| d.0).collect::<Vec<_>>();
        assert_eq!(dim(0.0).len(), 6, "two a repeat");
        assert!(dim(0.1)[0].0 < dim(0.0)[0].0, "marching");
    }
}
