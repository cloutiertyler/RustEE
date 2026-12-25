//! An agreed random-map game (`game::agreed::Agreed`) built from the user's files: its terms, its
//! map, and the world before the first tick with its computer players. The skirmish setup, the
//! LAN room, `cargo lan won-join` and `won-serve` and `cargo randommap` all start here.

use crate::arena::{Arena, SIGHT_PLAYERS};
use crate::files::database;
use crate::map::{Map, Wanted};
use crate::tables::{NationFiles, Tables};
use game::agreed::{Agreed, Files, Lent, Terms};
use game::computer::Computers;
use game::world::World;
use random_map::script::Inputs;
use std::path::Path;

/// What the port may add to a start that no game of the original's has.
#[derive(Clone, Copy, Debug, Default)]
pub struct Extra<'a> {
    /// The scenario editor's test play, which records little until its first tick.
    pub editor_test: bool,
    /// Slots that start with a civilization, by its powers' codes.
    pub civilizations: &'a [(u8, &'a [u16])],
}

/// The terms of `agreed`, its presets looked up in the user's tables.
pub fn terms(root: &Path, agreed: &Agreed<'_>) -> Result<Terms, String> {
    let resources = database(root, "dbstartingresources.dat")?;
    let variants = database(root, "dbgamevariant.dat")?;
    let world = database(root, "dbworld.dat")?;
    let files = Files { starting_resources: &resources, variants: &variants, world: &world };
    let attributes = crate::tables::attributes(root)?;
    let terms = Terms::read(agreed, files, &attributes)
        .map_err(|e| format!("the agreed game cannot be built: {e:?}"))?;
    assert_eq!(terms.seed, agreed.seed, "one seed");
    assert!(terms.seats.placed() >= 2, "a game to start");
    Ok(terms)
}

/// What the generator is asked for: the map of `agreed` under its `terms`.
pub fn wanted<'a>(agreed: &Agreed<'a>, terms: &Terms) -> Wanted<'a> {
    let players = terms.seats.placed();
    let allied = |a: usize, b: usize| terms.generator_allied(a, b);
    let wanted = Wanted {
        script: agreed.map,
        inputs: Inputs { player_count: players, size: terms.map_size, epoch: terms.script_epoch },
        seed: terms.seed,
        teams: random_map::catalog::team_list(usize::from(players), &allied),
        citizens: terms.citizens(),
        owners: terms.seats.generator_owners(),
    };
    assert_eq!(wanted.owners[0], 0, "the world's own");
    assert!(wanted.inputs.player_count >= 2, "players to place");
    wanted
}

/// The world of the game `terms` describe on `map`, in `arena`, by the rules of `tables`, before
/// its first tick. The arena is sized for the map ([`Arena::fits`]).
pub fn world<'a>(
    (tables, arena): (&'a Tables, &'a mut Arena),
    (terms, map): (&Terms, &Map),
    extra: Extra<'_>,
) -> Result<Box<World<'a>>, String> {
    let (grid, row) = (map.side * 2, map.side * 2 + 1);
    assert!(arena.fits(grid), "storage for this map");
    assert_eq!(map.heights.len(), (row * row) as usize, "a height per vertex");
    let lent = arena.lend();
    let classes = &tables.terrain_classes;
    let ground = rts_engine::map::Map::generated(
        map.side,
        map.side,
        SIGHT_PLAYERS,
        &mut |x, y| map.heights[(y * row + x) as usize],
        &mut |x, y| {
            let terrain = map.terrains.get((y * grid + x) as usize).copied().unwrap_or(0);
            (terrain, classes.get(usize::from(terrain)).copied().unwrap_or(0))
        },
        lent.map,
    )
    .map_err(|e| format!("map: {e:?}"))?;
    // On the heap from here on, as `scenario_game::world` has it.
    let mut world = Box::new(World::new(
        terms.seed,
        terms.slots(),
        ground,
        tables.rules(),
        lent.units,
        lent.stats,
        lent.path,
    ));
    world.set_editor_test_play(extra.editor_test);
    tables.lend(&mut world);
    let borrowed =
        Lent { animals: &tables.animals, herds: lent.herds, categories: &tables.categories };
    world.start_agreed(terms, &map.units, borrowed, extra.civilizations);
    Ok(world)
}

/// An agreed game with everything its world borrows.
#[derive(Debug)]
pub struct Game {
    pub terms: Terms,
    pub map: Map,
    pub tables: Tables,
    nations: NationFiles,
    arena: Arena,
}

impl Game {
    /// Reads the user's files under `root` and generates the map of `agreed`.
    pub fn build(root: &Path, agreed: &Agreed<'_>) -> Result<Game, String> {
        let terms = terms(root, agreed)?;
        assert_eq!(terms.lock_teams, agreed.lock_teams, "the game agreed");
        assert!(u32::from(terms.map_size) == agreed.map_size, "a size is never put back here");
        Game::of(root, terms, &wanted(agreed, &terms), &mut |_| Ok(()))
    }

    /// [`Game::build`] of `terms` and what its map is `wanted` to be, which a command may have
    /// changed from the agreed game's; `look` sees the generator's results.
    pub fn of(
        root: &Path,
        terms: Terms,
        wanted: &Wanted<'_>,
        look: &mut dyn FnMut(crate::map::Drawn<'_, '_>) -> Result<(), String>,
    ) -> Result<Game, String> {
        assert_eq!(wanted.seed, terms.seed, "the map's seed is the generator's");
        let map = crate::map::generate(root, wanted, look)?;
        let tables = Tables::load(root, terms.damage_factor)?;
        let nations = NationFiles::of(&tables);
        let arena = Arena::new(map.side * 2);
        assert!(arena.fits(map.side * 2), "storage for the map");
        Ok(Game { terms, map, tables, nations, arena })
    }

    /// The world before its first tick, and its computer players: every computer seat's, at the
    /// game's difficulty and preset, with the map's characteristics and a nation to pick each.
    pub fn start(&mut self) -> Result<(Box<World<'_>>, Computers<'_>), String> {
        let Game { terms, map, tables, nations, arena } = self;
        let tables: &Tables = tables;
        let world = world((tables, arena), (terms, map), Extra::default())?;
        let mask = terms.computers();
        let mut computers =
            Computers::new(&world, mask, &tables.attributes, tables.roster, terms.difficulty);
        computers.set_nations(nations.nations());
        computers.set_map_characteristics(map.characteristics);
        computers.set_resources(Some(terms.resources));
        assert_eq!(world.tick(), 0, "built, not run");
        assert_eq!(world.player_count(), terms.slots(), "a slot a seat");
        Ok((world, computers))
    }
}
