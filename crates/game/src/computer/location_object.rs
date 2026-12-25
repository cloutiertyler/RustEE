//! The object a sub-group's task location names (`EECPILocation +0xc`, the task's `+0x10c`;
//! `notes/computer_players.md` 5.2.32): an AI area, found again by its id
//! (`FUN_004111f6`), whose slot 8 gives a random point of it.
//!
//! A location built from a bare point (`EECPILocation` 0047c4bd, or reset by 0044e535) names
//! none; the response to an attack (0047111d), the wonder's defence (0047283e), the retreat
//! (00459de3), the pursuit (0045ec4e), the land region (00454485) and a combat manager's task
//! listed at a target (00470160) all build theirs so; one listed at a place names its rectangle. A
//! town's defence (`BuildTownDefenseGroup` 004753a9) and the guard post's threatened town
//! (`ChooseGuardPost_004769f7`, location kind 5) name the town. So does an area group's new
//! sub-group sent to one (00453e10, `area_groups`). A scenario's attack on a place (Create AI
//! Military Group 005ab8be, `ResetTileToArea` 0047c879) names the area's rectangle (location kind
//! 8, `crate::rectangle_areas`), or its continent where no rectangle was made for it (kind 1),
//! whose random point `FUN_00454c70` draws again for a tile of (0, 0) (`MoveTileToArea` 0047c63c,
//! `attack_group::located`). Three slots read the object:
//!
//! - **Slot 11** (`RefreshLocationFromObject` 0045a11d), state 6008's entry: with an active task
//!   and its object still standing, the object's random point (its draws), and when that lies on
//!   the map (`MapGetTileAtPoint` 0040dd00) the location takes it and the wait `+0x1bc` becomes
//!   now + `U(6000, 35000)`. With no object, or one gone, nothing is drawn and the wait stays.
//! - **Slot 115** (`IsKind1TaskActive` 0045f4f5, land's): a named object that is gone ends the
//!   task before anything else is tested.
//! - **Slot 64** (`OrderUnitToPoint` 0045d55b) resolves the object only for a location off the
//!   map, which no named location here is.
//! - **Slot 65** (`ApplyObjectLocation` 0045d624), run by each group's slot 2 at the set-up and
//!   a loaded game's start: the object is taken again from the location's tile ([`reread`]).
//!
//! The guard post's forest (location kind 3) is named too: it is the one object of the map's that
//! goes in a game, freed as its last tile loses its trees (`FUN_004285c6`), which ends the task
//! at its next re-test with no draw (NeoEE, fleet game 384, tick 6,826).
//!
//! So are its other posts: a choke point (kind 2), a hill (7), a cliff's area (10) and the area
//! itself (1), and what the sea's post (0045462a) and an area group's new unit (00453e10) are
//! sent to. Those stand all game, but slot 11 draws a new point of them whenever their task
//! enters 6008 (NeoEE, party game 7036, tick 28,726: a guard post's area taken at tick 7,786).

use super::guard_lists::{self, List};
use super::towns::{POINTS_MAX, TOWNS_MAX, Town};
use crate::world::World;

/// What a task's location names.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LocationObject {
    #[default]
    None,
    /// One of `owner`'s towns (`EETown`, location kind 5), by its id (the port's town id).
    Town { owner: u8, id: u32 },
    /// An AI area of the continent manager (location kind 1), by its id: a scenario's attack on
    /// a place names its continent (`ResetTileToArea` 0047c879 in 005ab8be).
    Area { id: u16 },
    /// A forest (location kind 3), by its id (`crate::forest_areas`): a guard post's.
    Forest { id: u16 },
    /// A choke point (location kind 2), by its id (`crate::choke_points`).
    Choke { id: u16 },
    /// A hill (location kind 7), by its id (`crate::continents`).
    Hill { id: u16 },
    /// An AI area held for its cliffs (location kind 10), by its id.
    Cliff { id: u16 },
    /// A rectangle area (location kind 8), by its id (`crate::rectangle_areas`): a scenario's
    /// attack on a place, or a listed task's.
    Rectangle { id: u16 },
}

/// The kinds as saved.
const NONE: u32 = 0;
const AREA: u32 = 1;
const CHOKE: u32 = 2;
const FOREST: u32 = 3;
const TOWN: u32 = 5;
const HILL: u32 = 7;
const RECTANGLE: u32 = 8;
const CLIFF: u32 = 10;

impl LocationObject {
    /// The object `id` of one of the guard post's lists, by the kind each names.
    pub(super) fn listed(list: List, id: u16) -> Self {
        assert!(id != 0, "ids from 1");
        let object = match list {
            List::Forests => Self::Forest { id },
            List::Touching => Self::Cliff { id },
            List::Hills => Self::Hill { id },
            List::Chokes => Self::Choke { id },
        };
        assert!(object.in_list() == Some((list, id)), "the same object back");
        object
    }

    /// The guard post's list that holds the object, and its id there.
    fn in_list(self) -> Option<(List, u16)> {
        match self {
            Self::Forest { id } => Some((List::Forests, id)),
            Self::Cliff { id } => Some((List::Touching, id)),
            Self::Hill { id } => Some((List::Hills, id)),
            Self::Choke { id } => Some((List::Chokes, id)),
            Self::None | Self::Town { .. } | Self::Area { .. } | Self::Rectangle { .. } => None,
        }
    }

    /// `owner`'s town `id`, or none for a town the world does not list (id 0).
    pub(super) fn town(owner: u8, id: u32) -> Self {
        let object = if id == 0 { Self::None } else { Self::Town { owner, id } };
        assert!(id == 0 || object != Self::None, "a listed town is named");
        assert!(id != 0 || object == Self::None, "a town by its id");
        object
    }

    /// Two words: the kind and owner, then the id.
    pub(super) fn words(self) -> [u32; 2] {
        let words = match self {
            Self::None => [NONE, 0],
            Self::Town { owner, id } => [TOWN | u32::from(owner) << 8, id],
            Self::Area { id } => [AREA, u32::from(id)],
            Self::Forest { id } => [FOREST, u32::from(id)],
            Self::Choke { id } => [CHOKE, u32::from(id)],
            Self::Hill { id } => [HILL, u32::from(id)],
            Self::Cliff { id } => [CLIFF, u32::from(id)],
            Self::Rectangle { id } => [RECTANGLE, u32::from(id)],
        };
        assert!(words[0] & 0xffff_0000 == 0, "a kind and an owner");
        assert!(words[0] & 0xff != NONE || words[1] == 0, "none names no id");
        words
    }

    /// From [`Self::words`]; `None` for a word no object writes.
    pub(super) fn from_words(words: [u32; 2]) -> Option<Self> {
        let owner = u8::try_from(words[0] >> 8 & 0xff).expect("masked");
        let object = match (words[0] & 0xff, words[0] >> 16) {
            (NONE, 0) if owner == 0 && words[1] == 0 => Self::None,
            (TOWN, 0) if words[1] != 0 => Self::Town { owner, id: words[1] },
            (AREA, 0) if owner == 0 && words[1] != 0 => {
                Self::Area { id: u16::try_from(words[1]).ok()? }
            }
            (kind @ (CHOKE | FOREST | HILL | CLIFF | RECTANGLE), 0)
                if owner == 0 && words[1] != 0 =>
            {
                let id = u16::try_from(words[1]).ok()?;
                match kind {
                    CHOKE => Self::Choke { id },
                    FOREST => Self::Forest { id },
                    HILL => Self::Hill { id },
                    RECTANGLE => Self::Rectangle { id },
                    _ => Self::Cliff { id },
                }
            }
            _ => return None,
        };
        assert_eq!(object.words(), words, "the same words back");
        Some(object)
    }
}

/// `FUN_004111f6` on the object's id: whether it still stands. A town stands while it is in its
/// owner's list (an emptied town leaves it, `crate::town_list`). `None` names nothing.
pub(super) fn stands(world: &World<'_>, object: LocationObject) -> bool {
    let stands = match object {
        LocationObject::None => false,
        LocationObject::Town { owner, id } => {
            world.towns_listed() && world.town_list(owner).at(id).is_some()
        }
        // The continent manager's areas stand for the whole game.
        LocationObject::Area { id } => world.continents().area(id).is_some(),
        LocationObject::Rectangle { id } => world.rectangle_areas().get(id).is_some(),
        LocationObject::Forest { .. }
        | LocationObject::Choke { .. }
        | LocationObject::Hill { .. }
        | LocationObject::Cliff { .. } => {
            object.in_list().is_some_and(|(list, id)| guard_lists::stands(world, list, id))
        }
    };
    assert!(!stands || object != LocationObject::None, "only an object stands");
    stands
}

/// The object's slot 8, a random point of it with its draws (`EETown::GetRandomPoint` 004a6da1,
/// [`super::towns::random_point`]); `None` when it names nothing or is gone, without a draw.
#[allow(clippy::large_stack_arrays, reason = "a player's town tiles, no allocation")]
pub(super) fn random_point(world: &mut World<'_>, object: LocationObject) -> Option<(i32, i32)> {
    if !stands(world, object) {
        return None;
    }
    if let LocationObject::Area { id } = object {
        // Slot 8 of an `EEAIArea` (`GetRandomPoint` 004115b4).
        return Some(super::towns::area_random_point(world, id));
    }
    if let LocationObject::Rectangle { id } = object {
        return world.rectangle_random_point(id);
    }
    if let Some((list, id)) = object.in_list() {
        return guard_lists::random_tile(world, list, id);
    }
    let LocationObject::Town { owner, id } = object else { return None };
    let mut towns = [Town::default(); TOWNS_MAX];
    let mut points = [(0i32, 0i32); POINTS_MAX];
    let count = super::towns::towns_with_points(world, owner, &mut towns, &mut points);
    let town = towns[..count].iter().find(|t| t.id == id).copied()?;
    let point = super::towns::random_point(world, &town, &points);
    assert!(town.id == id, "the town named");
    assert!(count <= TOWNS_MAX, "a bounded list");
    Some(point)
}

/// Slot 65 (`ApplyObjectLocation` 0045d624): a location naming an object takes it again from
/// its tile by its kind (`RefreshArea` 0047c6cc). For a town (kind 5), the owner's towns from
/// the last, the first whose kept hull holds the tile (`FUN_0040dda4`); with none the location
/// names nothing (kind 0, id 0). A forest (kind 3) is the one holding the tile
/// (`FindLinkedAreaContainingPoint_00425cc3`), a choke point (kind 2, `FUN_004257c2`) or a hill
/// (kind 7, `FUN_00425d38`) the one of the tile's area that holds it, and a cliff's area (kind
/// 10) the area record at the tile. A location naming nothing is left alone.
#[allow(clippy::large_stack_arrays, reason = "a player's town tiles, no allocation")]
pub(super) fn reread(
    world: &World<'_>,
    object: LocationObject,
    tile: (u16, u16),
) -> LocationObject {
    let owner = match object {
        LocationObject::Town { owner, .. } => owner,
        // Kind 1: the area record at the tile (`GetAreaRecordAtTile` 0041c537); none names
        // nothing.
        LocationObject::Area { .. } => {
            let id = world.record_at((i32::from(tile.0), i32::from(tile.1)));
            return if id == 0 { LocationObject::None } else { LocationObject::Area { id } };
        }
        LocationObject::Forest { .. } => {
            let at = (u32::from(tile.0), u32::from(tile.1));
            let on_map = world.map().tile(at.0, at.1).is_some();
            let found = if on_map { world.forest_at(at) } else { None };
            return found.map_or(LocationObject::None, |id| LocationObject::Forest { id });
        }
        LocationObject::Choke { .. } => {
            let id = world.choke_point_at((u32::from(tile.0), u32::from(tile.1)));
            return if id == 0 { LocationObject::None } else { LocationObject::Choke { id } };
        }
        LocationObject::Hill { .. } => {
            let id = world.map().hill(u32::from(tile.0), u32::from(tile.1));
            let area = world.record_at((i32::from(tile.0), i32::from(tile.1)));
            let held = world.continents().hill(id).is_some_and(|hill| hill.area == area);
            return if held { LocationObject::Hill { id } } else { LocationObject::None };
        }
        LocationObject::Cliff { .. } => {
            let id = world.record_at((i32::from(tile.0), i32::from(tile.1)));
            return if id == 0 { LocationObject::None } else { LocationObject::Cliff { id } };
        }
        // `GetRectangleAreaAt` 00426254; where none holds the tile the location keeps its id
        // (its kind alone goes to 0), which still finds the same record.
        LocationObject::Rectangle { .. } => {
            let found = world.rectangle_areas().holding((i32::from(tile.0), i32::from(tile.1)));
            return found.map_or(object, |id| LocationObject::Rectangle { id });
        }
        LocationObject::None => return object,
    };
    let mut towns = [Town::default(); TOWNS_MAX];
    let mut points = [(0i32, 0i32); POINTS_MAX];
    let count = super::towns::towns_with_points(world, owner, &mut towns, &mut points);
    let point = (i32::from(tile.0), i32::from(tile.1));
    let holder = towns[..count]
        .iter()
        .rev()
        .find(|town| town.hull_points > 0 && super::towns::hull(town, &points).contains(point));
    let found = holder.map_or(LocationObject::None, |town| LocationObject::town(owner, town.id));
    assert!(count <= TOWNS_MAX, "a bounded list");
    assert!(found == LocationObject::None || matches!(found, LocationObject::Town { .. }));
    found
}

#[cfg(test)]
mod tests {
    use super::LocationObject;

    /// Slot 65's re-read (0045d624 through `RefreshArea` 0047c6cc): a town named where its owner
    /// has no town whose hull holds the tile names nothing afterwards; a location naming nothing
    /// is left as it is.
    #[test]
    fn a_town_not_found_again_is_dropped() {
        let mut fixture = crate::world::tests::Fixture::sized(32);
        fixture.players = 3;
        let world = fixture.world(5);
        let town = LocationObject::Town { owner: 1, id: 7 };
        assert_eq!(super::reread(&world, town, (20, 20)), LocationObject::None, "no town");
        assert_eq!(super::reread(&world, LocationObject::None, (20, 20)), LocationObject::None);
    }

    /// Slot 65's re-read of an area (0047c6cc, kind 1): the area record at the tile, or
    /// nothing where the tile has none.
    #[test]
    fn an_area_is_found_again_at_its_tile() {
        let mut fixture = crate::world::tests::Fixture::sized(32);
        fixture.players = 3;
        let mut world = fixture.world(5);
        world.analyze_map();
        let area = world.record_at((20, 20));
        assert_ne!(area, 0, "land");
        let named = LocationObject::Area { id: area.wrapping_add(1) };
        assert_eq!(super::reread(&world, named, (20, 20)), LocationObject::Area { id: area });
    }

    /// The saved words of each object come back as the same object, and a word no object
    /// writes (an unknown kind, an id with no kind, a town with no id) is refused.
    #[test]
    fn words_round_trip() {
        let objects = [
            LocationObject::None,
            LocationObject::Town { owner: 3, id: 41 },
            LocationObject::Area { id: 7 },
            LocationObject::Forest { id: 9 },
            LocationObject::Choke { id: 2 },
            LocationObject::Hill { id: 4 },
            LocationObject::Cliff { id: 11 },
            LocationObject::Rectangle { id: 3 },
        ];
        for object in objects {
            assert_eq!(LocationObject::from_words(object.words()), Some(object));
        }
        assert_eq!(LocationObject::from_words([9, 1]), None, "a kind nothing is named by");
        assert_eq!(LocationObject::from_words([7, 0]), None, "a hill with no id");
        assert_eq!(LocationObject::from_words([0, 9]), None);
        assert_eq!(LocationObject::from_words([5 | 2 << 8, 0]), None);
        assert_eq!(LocationObject::from_words([1, 0]), None, "an area with no id");
        assert_eq!(LocationObject::from_words([3, 0]), None, "a forest with no id");
        assert_eq!(LocationObject::from_words([1 | 2 << 8, 7]), None, "an area has no owner");
    }
}
