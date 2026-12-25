//! What the generator needs from the game's data and lobby, and the start box it derives from
//! the script (`notes/random_maps.md` 4, 5.3, 5.9 and 5.13).
//!
//! The original's EXE hands the DLL a table of unit names with each unit's footprint
//! (`EERandomMap_cpp_0066dc35`: `max(1, class+0x58c)`), and the stages after painting read the
//! unit classes (terrain passability `+0x5d6`, the wall flag `+0x612`, the land-citizen class)
//! and each painted tile's tile class. The port's generator has no game data of its own, so the
//! caller describes them through a [`Catalog`].
//!
//! The start box (`S+0x220..0x22c`) is filled at the end of the DLL's settings reader
//! (`FUN_1000c268`): from 0, it takes in every fixed `PlaceUnit` and `PlaceWorldUnit` offset,
//! a unit of footprint 2 or more spanning `offset .. offset + footprint`, and then every
//! `PlaceWall` box, whose y extent the DLL folds into the x bounds (a bug kept here).

use crate::settings::{Resolved, Settings};

/// Tile classes a unit class says it may enter (`dbobjects` 0x2dc onward).
pub const TILE_CLASSES: usize = 12;
/// The cliff tile class (`EERandomMap_cpp_0066e482` marks such tiles occupied).
pub const CLIFF: u8 = 9;

/// One unit as the generator needs it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UnitInfo {
    /// The footprint's side in tiles, at least 1 (`max(1, class+0x58c)`).
    pub tile_size: u32,
    /// The tile classes it may stand on (`class+0x5d6`).
    pub passes: [bool; TILE_CLASSES],
    /// A land citizen (`EEUCLandCitizen`, unit class 6): counted against the player's cap.
    pub land_citizen: bool,
    /// A wall piece (`class+0x612`): `PlaceWall` lays only these.
    pub wall: bool,
    /// For a resource unit, its type in the DLL's order (0 stone, 1 gold, 2 tree, 3 berry,
    /// 4 animal, 5 fish, 6 iron): it repaints its tile with `ResourceTerrainTexture`.
    pub resource: Option<u8>,
}

impl UnitInfo {
    /// A one-tile unit that may stand anywhere and is nothing special.
    pub const PLAIN: UnitInfo = UnitInfo {
        tile_size: 1,
        passes: [true; TILE_CLASSES],
        land_citizen: false,
        wall: false,
        resource: None,
    };
}

/// The game's data and the lobby's choices, as the generator reads them.
#[allow(missing_debug_implementations, reason = "it holds closures")]
pub struct Catalog<'a> {
    /// A unit by the name the scripts give it; `None` for a name the game does not know.
    pub unit: &'a dyn Fn(&[u8]) -> Option<UnitInfo>,
    /// A painted terrain's tile class; `None` for a terrain the game does not know.
    pub tile_class: &'a dyn Fn(&[u8]) -> Option<u8>,
    /// Each player's team, in player order (see [`team_list`]).
    pub teams: [u8; 16],
    /// Each player's starting-citizen count (`player+0xa6c`, the lobby's citizens choice):
    /// land citizens past it are not placed.
    pub citizens: [u32; 16],
    /// A cliff record's faces by the name `CliffTexture` gives it (`dbcliffterrain`); `None`
    /// for a name the game does not know, and then no cliffs are painted.
    pub cliff: &'a dyn Fn(&[u8]) -> Option<crate::cliffs::CliffTerrains>,
}

/// Every player alone, no citizen cap, every unit [`UnitInfo::PLAIN`], every tile class 0.
pub fn plain<'a>() -> Catalog<'a> {
    let catalog = Catalog {
        unit: &plain_unit,
        tile_class: &plain_tile_class,
        teams: core::array::from_fn(|i| u8::try_from(i).expect("small")),
        citizens: [u32::MAX; 16],
        cliff: &no_cliff,
    };
    assert!(catalog.teams.windows(2).all(|w| w[0] < w[1]), "every player alone");
    assert!(catalog.citizens.iter().all(|c| *c == u32::MAX));
    catalog
}

fn no_cliff(name: &[u8]) -> Option<crate::cliffs::CliffTerrains> {
    assert!(name.len() < 1 << 16, "a script word");
    None
}

fn plain_unit(name: &[u8]) -> Option<UnitInfo> {
    assert!(name.len() < 1 << 16, "a script word");
    assert!(UnitInfo::PLAIN.passes.iter().all(|p| *p), "plain ground everywhere");
    Some(UnitInfo::PLAIN)
}

fn plain_tile_class(name: &[u8]) -> Option<u8> {
    assert!(name.len() < 1 << 16, "a script word");
    assert!(!name.contains(&0), "names hold no zero byte");
    Some(0)
}

/// The team list (`EERandomMap::BuildTeamList_0066c616`): in player order, each player not yet
/// on a team starts one, and every later player toward whom it is allied
/// (`allied(first, later)`, its stance `player+0x9e4` being 0) joins it. Returns each player's
/// team, numbered in the order the teams were started, so sorting players by team, stably,
/// gives the original's record order.
pub fn team_list(players: usize, allied: &dyn Fn(usize, usize) -> bool) -> [u8; 16] {
    assert!(players <= 16);
    let mut teams = [u8::MAX; 16];
    let mut next = 0u8;
    for first in 0..players {
        if teams[first] != u8::MAX {
            continue;
        }
        teams[first] = next;
        for (later, team) in teams.iter_mut().enumerate().take(players).skip(first + 1) {
            if *team == u8::MAX && allied(first, later) {
                *team = next;
            }
        }
        next += 1;
    }
    assert!(teams[..players].iter().all(|t| *t < 16), "every player on a team");
    assert!(usize::from(next) <= players);
    teams
}

/// The start-area rectangle around each start, `S+0x220..0x22c`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct StartBox {
    pub min_x: f32,
    pub max_x: f32,
    pub min_y: f32,
    pub max_y: f32,
}

impl StartBox {
    /// The box from the script's fixed placements and walls (`FUN_1000c268`, its tail).
    pub fn new(settings: &Settings<'_, '_>, catalog: &Catalog<'_>) -> StartBox {
        let mut bounds = StartBox::default();
        for entry in settings.entries() {
            let keyword = crate::keywords::KEYWORDS[usize::from(entry.keyword)].name;
            if keyword != "PlaceUnit" && keyword != "PlaceWorldUnit" {
                continue;
            }
            let Some((unit, x, y)) = placed(entry.values()) else { continue };
            let size = (catalog.unit)(unit).map_or(1, |u| u.tile_size.max(1));
            #[allow(clippy::cast_precision_loss, reason = "small footprints")]
            let (x_high, y_high) =
                if size < 2 { (x, y) } else { (size as f32 + x, size as f32 + y) };
            if x < bounds.min_x {
                bounds.min_x = x;
            }
            if bounds.max_x < x_high {
                bounds.max_x = x_high;
            }
            if y < bounds.min_y {
                bounds.min_y = y;
            }
            if bounds.max_y < y_high {
                bounds.max_y = y_high;
            }
        }
        bounds.walls(settings);
        assert!(bounds.min_x <= 0.0 && bounds.min_y <= 0.0, "the box holds its start");
        assert!(bounds.max_x >= 0.0 && bounds.max_y >= 0.0);
        bounds
    }

    /// The `PlaceWall` boxes, as the DLL folds them in: a lowered minimum leaves the maximum
    /// alone, and the y extent is compared with the x bounds.
    fn walls(&mut self, settings: &Settings<'_, '_>) {
        for entry in settings.all("PlaceWall") {
            let Some([x0, y0, x1, y1]) = wall_box(entry.values()) else { continue };
            #[allow(clippy::cast_precision_loss, reason = "small offsets")]
            let spans =
                [(x0.min(x1) as f32, x0.max(x1) as f32), (y0.min(y1) as f32, y0.max(y1) as f32)];
            for (low, high) in spans {
                if self.min_x <= low {
                    if self.max_x < high {
                        self.max_x = high;
                    }
                } else {
                    self.min_x = low;
                }
            }
        }
        assert!(self.min_x.is_finite() && self.max_x.is_finite());
        assert!(self.min_x <= self.max_x);
    }

    /// The largest bound's size, `P` in the rings' radius (`EERandomMap_cpp_0066e07e`).
    pub fn extent(&self) -> f32 {
        let extent =
            self.min_x.abs().max(self.max_x.abs()).max(self.min_y.abs()).max(self.max_y.abs());
        assert!(extent >= 0.0);
        assert!(extent.is_finite());
        extent
    }

    /// The box's larger side, rounded: what a player's push keeps from the map's edge beyond
    /// the edge distance (`FUN_10003ae0`).
    pub fn span(&self) -> i32 {
        let width = (self.max_x - self.min_x).abs();
        let height = (self.min_y - self.max_y).abs();
        let span =
            crate::random::round_ties_even(f64::from(if width <= height { height } else { width }));
        assert!(span >= 0);
        assert!(span < 1 << 20, "script offsets are small");
        span
    }
}

/// A unit from `dbobjects` by the name a script gives it, matched as the game matches names
/// (spaces and case ignored, `crate::forests::same_unit`), the first class in the game: its
/// footprint (`tile_size`, 0x194, at least 1), its passability (0x2dc onward, tile classes 0
/// and 5 sharing a byte), a land citizen for unit class 6, a resource for unit class 1 with an
/// amount, its `resource_type` (2 food, 3 wood, 4 stone, 5 gold, 6 iron) turned into the DLL's
/// type order, and a wall when `wall(class)` says so (unit set 9, `notes/world.md`).
pub fn unit_from_objects(
    table: &db::Table<'_>,
    name: &[u8],
    wall: &dyn Fn(u16) -> bool,
) -> Option<UnitInfo> {
    use db::generated::dbobjects::Row;
    let (position, row) = (0..table.count()).find_map(|p| {
        let row = Row::new(table.record(p)?)?;
        (row.in_game() && crate::forests::same_unit(name, row.name())).then_some((p, row))
    })?;
    let grass = row.passes_tile_class_0_and_5();
    let passes = [
        grass,
        row.passes_tile_class_1(),
        row.passes_tile_class_2(),
        row.passes_tile_class_3(),
        row.passes_tile_class_4(),
        grass,
        row.passes_tile_class_6(),
        row.passes_tile_class_7(),
        row.passes_tile_class_8(),
        row.passes_tile_class_9(),
        row.passes_tile_class_10(),
        row.passes_tile_class_11(),
    ];
    let resource = match row.resource_type() {
        _ if row.unit_class() != 1 || row.resource_amount() <= 0.0 => None,
        2 => Some(3),
        3 => Some(2),
        4 => Some(0),
        5 => Some(1),
        6 => Some(6),
        _ => None,
    };
    let class = u16::try_from(position).ok()?;
    let info = UnitInfo {
        tile_size: u32::try_from(row.tile_size()).unwrap_or(0).clamp(1, 64),
        passes,
        land_citizen: row.unit_class() == 6,
        wall: wall(class),
        resource,
    };
    assert!(info.tile_size >= 1);
    assert!(info.resource.is_none_or(|r| r < 7), "the DLL's seven types");
    Some(info)
}

/// The largest coordinate [`floor`] converts, either way.
pub(crate) const COORDINATE_MAX: f32 = 1.0e7;

/// The original's float-to-tile conversion: round to nearest, then one less when that is above
/// the value (`ROUND` and a decrement, everywhere in the map code), a floor.
pub fn floor(value: f32) -> i32 {
    // A coordinate a damaged script drove far off the map is held at the edge of what the
    // conversion takes; every real one is far inside it, so those are unchanged.
    let value = value.clamp(-COORDINATE_MAX, COORDINATE_MAX);
    assert!(value.abs() < 1.0e9, "tile coordinates");
    let rounded = crate::random::round_ties_even(f64::from(value));
    #[allow(clippy::cast_precision_loss, reason = "small coordinates")]
    let floored = if value < rounded as f32 { rounded - 1 } else { rounded };
    assert!(floored as f32 <= value && value < floored as f32 + 1.0);
    floored
}

/// A `PlaceUnit`-family statement's unit and its two numbers.
pub(crate) fn placed<'s>(values: &[Resolved<'s>]) -> Option<(&'s [u8], f32, f32)> {
    let (Some(Resolved::Name(unit)), Some(Resolved::Number(a)), Some(Resolved::Number(b))) =
        (values.first(), values.get(1), values.get(2))
    else {
        return None;
    };
    assert!(!unit.is_empty(), "a name has letters");
    #[allow(clippy::cast_possible_truncation, reason = "script values are small")]
    let found = (*unit, *a as f32, *b as f32);
    assert!(found.1.is_finite() && found.2.is_finite());
    Some(found)
}

/// A `PlaceWall (unit, x0, y0, x1, y1)` statement's box.
pub(crate) fn wall_box(values: &[Resolved<'_>]) -> Option<[i32; 4]> {
    let mut corners = [0i32; 4];
    for (at, corner) in corners.iter_mut().enumerate() {
        let Some(Resolved::Number(value)) = values.get(at + 1) else { return None };
        #[allow(clippy::cast_possible_truncation, reason = "clamped script values")]
        let value = value.clamp(-4096.0, 4096.0) as i32;
        *corner = value;
    }
    assert!(corners.iter().all(|c| c.abs() <= 4096));
    assert!(values.len() >= 5, "five arguments were read");
    Some(corners)
}

#[cfg(test)]
mod tests {
    use super::{StartBox, team_list};

    /// Players allied with the first unassigned player join its team, in player order; a later
    /// player's own alliances only count once it starts a team.
    #[test]
    fn teams_follow_the_first_players_stances() {
        let allied = |a: usize, b: usize| matches!((a, b), (0, 2) | (1, 3) | (3, 1));
        let teams = team_list(4, &allied);
        assert_eq!(&teams[..4], &[0, 1, 0, 1]);
        let alone = team_list(3, &|_, _| false);
        assert_eq!(&alone[..3], &[0, 1, 2]);
    }

    /// The span is the larger side, the extent the largest bound's size.
    #[test]
    fn a_box_measures_its_sides() {
        let bounds = StartBox { min_x: -1.0, max_x: 3.5, min_y: -2.0, max_y: 3.5 };
        assert_eq!(bounds.span(), 6, "5.5 rounds to the even 6");
        assert!((bounds.extent() - 3.5).abs() < 1.0e-6);
        assert_eq!(StartBox::default().span(), 0);
    }
}
